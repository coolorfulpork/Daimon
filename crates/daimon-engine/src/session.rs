// SPDX-License-Identifier: Apache-2.0
//! Stateful per-client input session handling key events, composition state,
//! Shift tap toggling, paging, and password/game pass-through rules.

use crate::lexicon::{Lexicon, LexiconMatch};
use daimon_ipc::protocol::{modifiers, CandidateItem, CompositionState, InputMode, IpcResponse, KeyEvent};
use std::sync::Arc;

// Windows virtual-key codes used by the state machine.
const VK_BACK: u16 = 0x08;
const VK_RETURN: u16 = 0x0D;
const VK_SHIFT: u16 = 0x10;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_PRIOR: u16 = 0x21; // Page Up
const VK_NEXT: u16 = 0x22; // Page Down
const VK_UP: u16 = 0x26;
const VK_DOWN: u16 = 0x28;
const VK_LSHIFT: u16 = 0xA0;
const VK_RSHIFT: u16 = 0xA1;
const VK_OEM_PLUS: u16 = 0xBB; // '='
const VK_OEM_MINUS: u16 = 0xBD; // '-'

/// Default number of candidates displayed per page.
pub const DEFAULT_PAGE_SIZE: usize = 7;

/// Stateful input session bound to a single client connection.
#[derive(Debug)]
pub struct InputSession {
    lexicon: Arc<Lexicon>,
    mode: InputMode,
    has_focus: bool,
    is_password: bool,
    preedit: String,
    matches: Vec<LexiconMatch>,
    page_size: usize,
    page_index: usize,
    selected_on_page: usize,
    shift_down: bool,
    shift_tap_armed: bool,
}

impl InputSession {
    pub fn new(lexicon: Arc<Lexicon>, initial_mode: InputMode) -> Self {
        Self {
            lexicon,
            mode: initial_mode,
            has_focus: true,
            is_password: false,
            preedit: String::new(),
            matches: Vec::new(),
            page_size: DEFAULT_PAGE_SIZE,
            page_index: 0,
            selected_on_page: 0,
            shift_down: false,
            shift_tap_armed: false,
        }
    }

    pub fn mode(&self) -> InputMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: InputMode) {
        self.mode = mode;
        if mode != InputMode::Chinese {
            self.clear_composition();
        }
    }

    pub fn set_focus(&mut self, has_focus: bool, is_password: bool) {
        self.has_focus = has_focus;
        self.is_password = is_password;
        if !has_focus || is_password {
            self.clear_composition();
            self.shift_down = false;
            self.shift_tap_armed = false;
        }
    }

    pub fn reset(&mut self) {
        self.clear_composition();
        self.shift_down = false;
        self.shift_tap_armed = false;
    }

    pub fn composition(&self) -> Option<CompositionState> {
        self.build_composition()
    }

    pub fn handle_key(&mut self, event: KeyEvent) -> IpcResponse {
        // Password fields and game pass-through mode always bypass IME processing.
        if self.is_password || self.mode == InputMode::GamePassThrough {
            self.shift_down = false;
            self.shift_tap_armed = false;
            return IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: self.mode,
            };
        }

        // Single-tap Shift toggles between Chinese and English.
        if is_shift_vk(event.virtual_key) {
            return self.handle_shift(event);
        }

        // Any other key-down cancels a pending Shift tap (prevents Shift+A from toggling).
        if !event.is_key_up && (self.shift_down || self.shift_tap_armed) {
            self.shift_tap_armed = false;
        }

        // Ignore key-up events for non-Shift keys.
        if event.is_key_up {
            return self.passthrough();
        }

        // English mode passes through all non-Shift keys.
        if self.mode == InputMode::English {
            return self.passthrough();
        }

        // Ctrl/Alt chords always pass through (e.g. Ctrl+C, Ctrl+V, Alt+Tab).
        if (event.modifiers & (modifiers::CTRL | modifiers::ALT)) != 0 {
            return self.passthrough();
        }

        // When no composition is active, Shift-modified letters or Caps Lock pass through.
        if self.preedit.is_empty()
            && (event.modifiers & (modifiers::SHIFT | modifiers::CAPS_LOCK)) != 0
        {
            return self.passthrough();
        }

        match event.virtual_key {
            0x41..=0x5A => {
                // Only lowercase ASCII letters enter pinyin preedit; if Shift is held
                // during composition, pass through or treat strictly as cancelled chord.
                if (event.modifiers & modifiers::SHIFT) != 0 {
                    return self.passthrough();
                }
                let ch = (event.virtual_key as u8 + 32) as char;
                self.preedit.push(ch);
                self.refresh_candidates(true);
                self.consumed(None)
            }
            VK_BACK => {
                if self.preedit.is_empty() {
                    return self.passthrough();
                }
                self.preedit.pop();
                if self.preedit.is_empty() {
                    self.clear_composition();
                } else {
                    self.refresh_candidates(true);
                }
                self.consumed(None)
            }
            VK_ESCAPE => {
                if self.preedit.is_empty() {
                    return self.passthrough();
                }
                self.clear_composition();
                self.consumed(None)
            }
            VK_RETURN => {
                if self.preedit.is_empty() {
                    return self.passthrough();
                }
                let raw = std::mem::take(&mut self.preedit);
                self.clear_composition();
                self.consumed(Some(raw))
            }
            VK_SPACE => {
                if self.preedit.is_empty() {
                    return self.passthrough();
                }
                let commit = self.commit_candidate_at(self.selected_on_page);
                self.consumed(commit)
            }
            0x31..=0x37 => {
                if self.preedit.is_empty() {
                    return self.passthrough();
                }
                let idx = (event.virtual_key - 0x31) as usize;
                let commit = self.commit_candidate_at(idx);
                self.consumed(commit)
            }
            VK_UP => {
                if self.preedit.is_empty() {
                    return self.passthrough();
                }
                self.move_selection(-1);
                self.consumed(None)
            }
            VK_DOWN => {
                if self.preedit.is_empty() {
                    return self.passthrough();
                }
                self.move_selection(1);
                self.consumed(None)
            }
            VK_OEM_MINUS | VK_PRIOR => {
                if self.preedit.is_empty() {
                    return self.passthrough();
                }
                self.change_page(-1);
                self.consumed(None)
            }
            VK_OEM_PLUS | VK_NEXT => {
                if self.preedit.is_empty() {
                    return self.passthrough();
                }
                self.change_page(1);
                self.consumed(None)
            }
            _ => self.passthrough(),
        }
    }

    fn handle_shift(&mut self, event: KeyEvent) -> IpcResponse {
        if !event.is_key_up {
            // Ignore OS auto-repeat key-down events while Shift is already held.
            if !self.shift_down {
                self.shift_down = true;
                self.shift_tap_armed =
                    (event.modifiers & (modifiers::CTRL | modifiers::ALT)) == 0;
            }
            return self.passthrough();
        }

        self.shift_down = false;
        let should_toggle = self.shift_tap_armed;
        self.shift_tap_armed = false;

        if !should_toggle {
            return self.passthrough();
        }

        let mut commit_text = None;
        self.mode = match self.mode {
            InputMode::Chinese => {
                if !self.preedit.is_empty() {
                    commit_text = Some(std::mem::take(&mut self.preedit));
                    self.clear_composition();
                }
                InputMode::English
            }
            InputMode::English => InputMode::Chinese,
            InputMode::GamePassThrough => InputMode::GamePassThrough,
        };

        IpcResponse::StateUpdate {
            consume: false,
            commit_text,
            composition: self.build_composition(),
            mode: self.mode,
        }
    }

    fn refresh_candidates(&mut self, reset_selection: bool) {
        self.matches = self.lexicon.lookup(&self.preedit);
        if reset_selection {
            self.page_index = 0;
            self.selected_on_page = 0;
        } else {
            let max_page = self.total_pages().saturating_sub(1);
            self.page_index = self.page_index.min(max_page);
            let page_len = self.current_page_len();
            if page_len == 0 {
                self.selected_on_page = 0;
            } else {
                self.selected_on_page = self.selected_on_page.min(page_len - 1);
            }
        }
    }

    fn commit_candidate_at(&mut self, index_on_page: usize) -> Option<String> {
        let global_idx = self.page_index * self.page_size + index_on_page;
        if let Some(m) = self.matches.get(global_idx).cloned() {
            let consume_len = m.matched_len.min(self.preedit.len());
            if consume_len >= self.preedit.len() {
                self.clear_composition();
            } else {
                self.preedit.drain(..consume_len);
                self.refresh_candidates(true);
            }
            Some(m.text)
        } else if self.matches.is_empty() && index_on_page == 0 {
            let raw = std::mem::take(&mut self.preedit);
            self.clear_composition();
            Some(raw)
        } else {
            None
        }
    }

    fn move_selection(&mut self, delta: isize) {
        let total = self.matches.len();
        if total == 0 {
            return;
        }
        let current = self.page_index * self.page_size + self.selected_on_page;
        let next = if delta > 0 {
            (current + 1) % total
        } else if current == 0 {
            total - 1
        } else {
            current - 1
        };
        self.page_index = next / self.page_size;
        self.selected_on_page = next % self.page_size;
    }

    fn change_page(&mut self, delta: isize) {
        let pages = self.total_pages();
        if pages <= 1 {
            return;
        }
        let next_page = if delta > 0 {
            (self.page_index + 1).min(pages - 1)
        } else {
            self.page_index.saturating_sub(1)
        };
        if next_page != self.page_index {
            self.page_index = next_page;
            self.selected_on_page = 0;
        }
    }

    fn total_pages(&self) -> usize {
        if self.matches.is_empty() {
            0
        } else {
            self.matches.len().div_ceil(self.page_size)
        }
    }

    fn current_page_len(&self) -> usize {
        let start = self.page_index * self.page_size;
        if start >= self.matches.len() {
            0
        } else {
            (self.matches.len() - start).min(self.page_size)
        }
    }

    fn clear_composition(&mut self) {
        self.preedit.clear();
        self.matches.clear();
        self.page_index = 0;
        self.selected_on_page = 0;
    }

    fn build_composition(&self) -> Option<CompositionState> {
        if self.preedit.is_empty() {
            return None;
        }
        let start = self.page_index * self.page_size;
        let end = (start + self.page_size).min(self.matches.len());
        let candidates = if start < end {
            self.matches[start..end]
                .iter()
                .map(|m| CandidateItem {
                    text: m.text.clone(),
                    comment: None,
                })
                .collect()
        } else {
            Vec::new()
        };

        Some(CompositionState {
            preedit: self.preedit.clone(),
            candidates,
            selected: self.selected_on_page as u16,
            page_index: self.page_index as u16,
            total_candidates: self.matches.len().min(u16::MAX as usize) as u16,
        })
    }

    fn consumed(&self, commit_text: Option<String>) -> IpcResponse {
        IpcResponse::StateUpdate {
            consume: true,
            commit_text,
            composition: self.build_composition(),
            mode: self.mode,
        }
    }

    fn passthrough(&self) -> IpcResponse {
        IpcResponse::StateUpdate {
            consume: false,
            commit_text: None,
            composition: self.build_composition(),
            mode: self.mode,
        }
    }
}

fn is_shift_vk(vk: u16) -> bool {
    matches!(vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_down(vk: u16) -> KeyEvent {
        KeyEvent {
            virtual_key: vk,
            scan_code: 0,
            modifiers: 0,
            is_key_up: false,
        }
    }

    fn key_up(vk: u16) -> KeyEvent {
        KeyEvent {
            virtual_key: vk,
            scan_code: 0,
            modifiers: 0,
            is_key_up: true,
        }
    }

    fn type_ascii(session: &mut InputSession, text: &str) {
        for b in text.bytes() {
            let vk = b.to_ascii_uppercase() as u16;
            let resp = session.handle_key(key_down(vk));
            match resp {
                IpcResponse::StateUpdate { consume, .. } => assert!(consume),
                _ => panic!("expected StateUpdate"),
            }
            let _ = session.handle_key(key_up(vk));
        }
    }

    #[test]
    fn nihao_space_commits_greeting() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex, InputMode::Chinese);
        type_ascii(&mut session, "nihao");
        let resp = session.handle_key(key_down(VK_SPACE));
        assert_eq!(
            resp,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("你好".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
    }

    #[test]
    fn zhongwen_digit_one_commits_word() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex, InputMode::Chinese);
        type_ascii(&mut session, "zhongwen");
        let resp = session.handle_key(key_down(0x31)); // '1'
        assert_eq!(
            resp,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("中文".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
    }

    #[test]
    fn backspace_esc_and_enter_work() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex, InputMode::Chinese);

        // Backspace trims preedit and updates candidates.
        type_ascii(&mut session, "nihaox");
        let resp = session.handle_key(key_down(VK_BACK));
        match resp {
            IpcResponse::StateUpdate {
                consume,
                commit_text,
                composition: Some(comp),
                ..
            } => {
                assert!(consume);
                assert_eq!(commit_text, None);
                assert_eq!(comp.preedit, "nihao");
                assert_eq!(comp.candidates[0].text, "你好");
            }
            other => panic!("unexpected response: {other:?}"),
        }

        // Escape clears composition without commit.
        let esc = session.handle_key(key_down(VK_ESCAPE));
        assert_eq!(
            esc,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // Enter commits raw ASCII preedit.
        type_ascii(&mut session, "abc");
        let enter = session.handle_key(key_down(VK_RETURN));
        assert_eq!(
            enter,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("abc".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
    }

    #[test]
    fn shift_tap_toggles_mode_but_chord_does_not() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex, InputMode::Chinese);

        // Pure Shift tap: Chinese -> English.
        let _ = session.handle_key(KeyEvent {
            virtual_key: VK_LSHIFT,
            scan_code: 0x2A,
            modifiers: modifiers::SHIFT,
            is_key_up: false,
        });
        let up = session.handle_key(KeyEvent {
            virtual_key: VK_LSHIFT,
            scan_code: 0x2A,
            modifiers: 0,
            is_key_up: true,
        });
        assert_eq!(
            up,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::English,
            }
        );

        // Pure Shift tap again: English -> Chinese.
        let _ = session.handle_key(key_down(VK_SHIFT));
        let up2 = session.handle_key(key_up(VK_SHIFT));
        assert_eq!(
            up2,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // Shift + A chord must NOT toggle mode.
        let _ = session.handle_key(KeyEvent {
            virtual_key: VK_LSHIFT,
            scan_code: 0x2A,
            modifiers: modifiers::SHIFT,
            is_key_up: false,
        });
        let a = session.handle_key(KeyEvent {
            virtual_key: b'A' as u16,
            scan_code: 0x1E,
            modifiers: modifiers::SHIFT,
            is_key_up: false,
        });
        assert_eq!(
            a,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        let up_after_chord = session.handle_key(key_up(VK_LSHIFT));
        assert_eq!(
            up_after_chord,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );
    }

    #[test]
    fn password_and_game_passthrough_do_not_consume_or_toggle() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex.clone(), InputMode::Chinese);
        session.set_focus(true, true);

        let r = session.handle_key(key_down(b'A' as u16));
        assert_eq!(
            r,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // Shift tap in password field must not toggle mode.
        let _ = session.handle_key(key_down(VK_SHIFT));
        let shift_up = session.handle_key(key_up(VK_SHIFT));
        assert_eq!(
            shift_up,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // GamePassThrough always passes through and keeps mode intact.
        let mut game_session = InputSession::new(lex, InputMode::GamePassThrough);
        let w = game_session.handle_key(key_down(b'W' as u16));
        assert_eq!(
            w,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::GamePassThrough,
            }
        );
        let _ = game_session.handle_key(key_down(VK_LSHIFT));
        let gs = game_session.handle_key(key_up(VK_LSHIFT));
        assert_eq!(
            gs,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::GamePassThrough,
            }
        );
    }

    #[test]
    fn selection_and_paging_navigate_candidates() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex, InputMode::Chinese);
        type_ascii(&mut session, "shi");

        // Down moves selected to 1.
        let down = session.handle_key(key_down(VK_DOWN));
        let comp = match down {
            IpcResponse::StateUpdate {
                composition: Some(c),
                ..
            } => c,
            other => panic!("unexpected: {other:?}"),
        };
        assert_eq!(comp.selected, 1);
        assert!(comp.total_candidates > 7);

        // '=' moves to next page.
        let next = session.handle_key(key_down(VK_OEM_PLUS));
        let comp2 = match next {
            IpcResponse::StateUpdate {
                composition: Some(c),
                ..
            } => c,
            other => panic!("unexpected: {other:?}"),
        };
        assert_eq!(comp2.page_index, 1);
        assert_eq!(comp2.selected, 0);

        // '-' returns to previous page.
        let prev = session.handle_key(key_down(VK_OEM_MINUS));
        let comp3 = match prev {
            IpcResponse::StateUpdate {
                composition: Some(c),
                ..
            } => c,
            other => panic!("unexpected: {other:?}"),
        };
        assert_eq!(comp3.page_index, 0);
        assert_eq!(comp3.selected, 0);
    }

    #[test]
    fn lexicon_contains_required_everyday_entries() {
        let lex = Lexicon::new();
        assert!(lex.len() >= 300);
        for (py, expected) in [
            ("nihao", "你好"),
            ("zhongwen", "中文"),
            ("shurufa", "输入法"),
            ("youxi", "游戏"),
            ("diannao", "电脑"),
            ("xiexie", "谢谢"),
            ("meiwenti", "没问题"),
        ] {
            let hits = lex.lookup(py);
            assert!(!hits.is_empty(), "missing entry for {py}");
            assert_eq!(hits[0].text, expected, "unexpected top candidate for {py}");
        }
    }
}
