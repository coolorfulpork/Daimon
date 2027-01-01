// SPDX-License-Identifier: Apache-2.0
//! Stateful per-client input session handling key events, unified lattice decoding,
//! Shift tap toggling, paging, Ctrl+Del suppression, backspace-after-commit retraction,
//! smart half-width numeric punctuation, URL/email passthrough, Chinese punctuation,
//! and password/game pass-through rules.

use crate::decoder::{DecodeResult, DecodedCandidate, DecoderConfig, FuzzyConfig, LatticeDecoder};
use crate::dict_format::CompiledDict;
use crate::game_profile::GameProfile;
use crate::habits::HabitStore;
use crate::lexicon::Lexicon;
use crate::scheme::PinyinScheme;
use daimon_ipc::protocol::{
    modifiers, CandidateItem, CompositionState, InputMode, IpcResponse, KeyEvent,
};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

// Windows virtual-key codes and scan codes used by the state machine.
const VK_BACK: u16 = 0x08;
const VK_RETURN: u16 = 0x0D;
const VK_SHIFT: u16 = 0x10;
const VK_MENU: u16 = 0x12;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_PRIOR: u16 = 0x21; // Page Up
const VK_NEXT: u16 = 0x22; // Page Down
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_DELETE: u16 = 0x2E;
const VK_LSHIFT: u16 = 0xA0;
const VK_RSHIFT: u16 = 0xA1;
const VK_RMENU: u16 = 0xA5;
const VK_OEM_1: u16 = 0xBA; // ';:'
const VK_OEM_PLUS: u16 = 0xBB; // '=+'
const VK_OEM_COMMA: u16 = 0xBC; // ',<'
const VK_OEM_MINUS: u16 = 0xBD; // '-_'
const VK_OEM_PERIOD: u16 = 0xBE; // '.>'
const VK_OEM_2: u16 = 0xBF; // '/?'
const VK_OEM_3: u16 = 0xC0; // '`~'
const VK_OEM_4: u16 = 0xDB; // '[{'
const VK_OEM_5: u16 = 0xDC; // '\|'
const VK_OEM_6: u16 = 0xDD; // ']}'
const VK_OEM_7: u16 = 0xDE; // ''"'
const SCAN_LSHIFT: u16 = 0x2A;
const SCAN_RALT: u16 = 0x138;

/// Default number of candidates displayed per page.
pub const DEFAULT_PAGE_SIZE: usize = 7;

static SHARED_STARTER_DICT: OnceLock<Arc<CompiledDict>> = OnceLock::new();

pub(crate) fn starter_compiled_dict() -> Arc<CompiledDict> {
    Arc::clone(SHARED_STARTER_DICT.get_or_init(|| Arc::new(CompiledDict::from_starter())))
}

/// Returns true if `s` resembles a URL or email address that should commit verbatim ASCII.
pub fn is_url_or_email(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    if low == "http"
        || low == "https"
        || low.starts_with("http://")
        || low.starts_with("https://")
        || low.starts_with("http:")
        || low.starts_with("https:")
        || low.starts_with("www.")
        || low.contains('@')
    {
        return true;
    }

    const TLDS: &[&str] = &[".com", ".cn", ".org", ".net", ".io", ".edu", ".gov", ".dev"];
    for tld in TLDS {
        if low.len() > tld.len() {
            if low.ends_with(tld) {
                return true;
            }
            if let Some(pos) = low.find(tld) {
                let after = pos + tld.len();
                if let Some(&b) = low.as_bytes().get(after) {
                    if matches!(b, b'/' | b'?' | b'#' | b':') {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Stateful input session bound to a single client connection.
#[derive(Debug)]
pub struct InputSession {
    _lexicon: Arc<Lexicon>,
    dict: Arc<RwLock<Arc<CompiledDict>>>,
    habits: Arc<Mutex<HabitStore>>,
    decoder_config: DecoderConfig,
    mode: InputMode,
    app_name: Option<String>,
    has_focus: bool,
    is_password: bool,
    preedit: String,
    formatted_preedit: String,
    caret_pos: usize,
    candidates: Vec<DecodedCandidate>,
    page_size: usize,
    page_index: usize,
    selected_on_page: usize,
    shift_down: bool,
    shift_tap_armed: bool,
    shift_down_at: Option<std::time::Instant>,
    ralt_down: bool,
    last_committed_digit: bool,
    last_committed_word: Option<String>,
    last_commit_class: u8,
    auto_cn_en_space: bool,
    segmented_syllables: Vec<String>,
    segmented_text: String,
    open_double_quote: bool,
    open_single_quote: bool,
    game_profile: Option<GameProfile>,
    in_game_chat: bool,
    in_game_console: bool,
}

impl InputSession {
    /// Creates a backward-compatible session backed by the compiled starter dictionary
    /// and an isolated in-memory `HabitStore`.
    pub fn new(lexicon: Arc<Lexicon>, initial_mode: InputMode) -> Self {
        let dict = Arc::new(RwLock::new(starter_compiled_dict()));
        let habits = Arc::new(Mutex::new(HabitStore::in_memory()));
        Self::with_engine(lexicon, dict, habits, DecoderConfig::default(), initial_mode)
    }

    /// Creates a session connected to a shared `Engine` dictionary, `HabitStore`, and `DecoderConfig`.
    pub fn with_engine(
        lexicon: Arc<Lexicon>,
        dict: Arc<RwLock<Arc<CompiledDict>>>,
        habits: Arc<Mutex<HabitStore>>,
        decoder_config: DecoderConfig,
        initial_mode: InputMode,
    ) -> Self {
        let page_size = decoder_config.max_candidates.clamp(1, 9);
        Self {
            _lexicon: lexicon,
            dict,
            habits,
            decoder_config,
            mode: initial_mode,
            app_name: None,
            has_focus: true,
            is_password: false,
            preedit: String::new(),
            formatted_preedit: String::new(),
            caret_pos: 0,
            candidates: Vec::new(),
            page_size,
            page_index: 0,
            selected_on_page: 0,
            shift_down: false,
            shift_tap_armed: false,
            shift_down_at: None,
            ralt_down: false,
            last_committed_digit: false,
            last_committed_word: None,
            last_commit_class: 0,
            auto_cn_en_space: false,
            segmented_syllables: Vec::new(),
            segmented_text: String::new(),
            open_double_quote: true,
            open_single_quote: true,
            game_profile: None,
            in_game_chat: false,
            in_game_console: false,
        }
    }

    pub fn mode(&self) -> InputMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: InputMode) {
        self.mode = mode;
        if mode != InputMode::Chinese {
            self.clear_composition();
            self.last_committed_digit = false;
        }
    }

    pub fn is_password(&self) -> bool {
        self.is_password
    }

    pub fn set_app_name(&mut self, app_name: impl Into<String>) {
        self.app_name = Some(app_name.into());
    }

    pub fn app_name(&self) -> Option<&str> {
        self.app_name.as_deref()
    }

    /// Associates or clears a per-game shield profile for this session.
    ///
    /// When `Some`, switches immediately into `InputMode::GamePassThrough` and
    /// resets in-game chat/console flags and any active composition.
    pub fn set_game_profile(&mut self, profile: Option<GameProfile>) {
        self.in_game_chat = false;
        self.in_game_console = false;
        self.ralt_down = false;
        let has_profile = profile.is_some();
        self.game_profile = profile;
        if has_profile {
            self.mode = InputMode::GamePassThrough;
            self.clear_composition();
            self.shift_down = false;
            self.shift_tap_armed = false;
            self.last_committed_digit = false;
            self.last_committed_word = None;
            self.last_commit_class = 0;
            self.segmented_syllables.clear();
            self.segmented_text.clear();
            if let Ok(mut h) = self.habits.lock() {
                h.break_composition_chain();
                h.clear_retraction_window();
            }
        }
    }

    pub fn game_profile(&self) -> Option<&GameProfile> {
        self.game_profile.as_ref()
    }

    pub fn is_game_shield_active(&self) -> bool {
        self.game_profile.is_some()
    }

    pub fn in_game_chat(&self) -> bool {
        self.in_game_chat
    }

    pub fn in_game_console(&self) -> bool {
        self.in_game_console
    }

    pub fn set_scheme(&mut self, scheme: PinyinScheme) {
        self.decoder_config.scheme = scheme;
        if !self.preedit.is_empty() {
            self.refresh_candidates(true, HabitStore::now_secs());
        }
    }

    pub fn set_fuzzy_config(&mut self, fuzzy: FuzzyConfig) {
        self.decoder_config.fuzzy = fuzzy;
        if !self.preedit.is_empty() {
            self.refresh_candidates(true, HabitStore::now_secs());
        }
    }

    pub fn set_typo_correction(&mut self, enabled: bool) {
        self.decoder_config.enable_typo_correction = enabled;
        if !self.preedit.is_empty() {
            self.refresh_candidates(true, HabitStore::now_secs());
        }
    }

    pub fn set_mixed_english(&mut self, enabled: bool) {
        self.decoder_config.mixed_english = enabled;
        if !self.preedit.is_empty() {
            self.refresh_candidates(true, HabitStore::now_secs());
        }
    }

    pub fn has_active_preedit(&self) -> bool {
        !self.preedit.is_empty()
    }

    pub fn chinese_punctuation(&self) -> bool {
        self.decoder_config.chinese_punctuation
    }

    pub fn set_chinese_punctuation(&mut self, enabled: bool) {
        self.decoder_config.chinese_punctuation = enabled;
    }

    pub fn special_font(&self) -> crate::symbols_fonts::SpecialFontStyle {
        self.decoder_config.special_font
    }

    pub fn set_special_font(&mut self, style: crate::symbols_fonts::SpecialFontStyle) {
        self.decoder_config.special_font = style;
        if !self.preedit.is_empty() {
            self.refresh_candidates(true, HabitStore::now_secs());
        }
    }

    pub fn set_page_size(&mut self, page_size: usize) {
        let clamped = page_size.clamp(5, 9);
        self.page_size = clamped;
        self.decoder_config.max_candidates = clamped;
        self.page_index = 0;
        self.selected_on_page = 0;
    }

    pub fn set_auto_cn_en_space(&mut self, enabled: bool) {
        self.auto_cn_en_space = enabled;
        if !enabled {
            self.last_commit_class = 0;
        }
    }

    pub fn auto_cn_en_space(&self) -> bool {
        self.auto_cn_en_space
    }

    fn apply_auto_spacing(&mut self, raw: String) -> String {
        if !self.auto_cn_en_space || raw.is_empty() {
            return raw;
        }
        let first_ch = match raw.chars().next() {
            Some(c) => c,
            None => return raw,
        };
        let last_ch = match raw.chars().last() {
            Some(c) => c,
            None => return raw,
        };
        let first_cls = char_spacing_class(first_ch);
        let last_cls = char_spacing_class(last_ch);
        let need_space = (self.last_commit_class == 1 && first_cls == 2)
            || (self.last_commit_class == 2 && first_cls == 1);
        self.last_commit_class = last_cls;
        if need_space {
            let mut spaced = String::with_capacity(raw.len() + 1);
            spaced.push(' ');
            spaced.push_str(&raw);
            spaced
        } else {
            raw
        }
    }

    pub fn habits(&self) -> Arc<Mutex<HabitStore>> {
        Arc::clone(&self.habits)
    }

    pub fn set_focus(&mut self, has_focus: bool, is_password: bool) {
        self.handle_focus_changed(has_focus, is_password);
    }

    pub fn handle_focus_changed(&mut self, has_focus: bool, is_password: bool) {
        self.has_focus = has_focus;
        self.is_password = is_password;
        if !has_focus || is_password {
            self.clear_composition();
            self.shift_down = false;
            self.shift_tap_armed = false;
            self.ralt_down = false;
            self.last_committed_digit = false;
            self.last_committed_word = None;
            self.last_commit_class = 0;
            self.segmented_syllables.clear();
            self.segmented_text.clear();
            if let Ok(mut h) = self.habits.lock() {
                h.break_composition_chain();
                h.clear_retraction_window();
            }
        }
        if !has_focus {
            self.in_game_chat = false;
            self.in_game_console = false;
            if self.game_profile.is_some() {
                self.mode = InputMode::GamePassThrough;
            }
        }
    }

    pub fn reset(&mut self) {
        self.clear_composition();
        self.shift_down = false;
        self.shift_tap_armed = false;
        self.ralt_down = false;
        self.last_committed_digit = false;
        self.last_committed_word = None;
        self.in_game_chat = false;
        self.in_game_console = false;
        if self.game_profile.is_some() {
            self.mode = InputMode::GamePassThrough;
        }
        if let Ok(mut h) = self.habits.lock() {
            h.break_composition_chain();
            h.clear_retraction_window();
        }
    }

    pub fn composition(&self) -> Option<CompositionState> {
        self.build_composition()
    }

    /// Processes a key event using the current system wall-clock timestamp.
    pub fn handle_key(&mut self, event: KeyEvent) -> IpcResponse {
        self.handle_key_at(event, HabitStore::now_secs())
    }

    /// Observes a `TestKey` event under Windows TSF semantics where `OnTestKeyDown` /
    /// `OnTestKeyUp` returning `FALSE` (`PassThrough`) prevents Windows from calling
    /// `OnKeyDown` / `OnKeyUp`. Tracks Shift transitions and toggles `Chinese <-> English`
    /// on idle single-tap Shift release while staying idempotent for duplicate `TestKey`
    /// probes and non-Shift keys.
    pub fn observe_test_key(&mut self, event: KeyEvent) -> bool {
        if self.is_password
            || (self.game_profile.is_some() && !self.in_game_chat)
            || self.mode == InputMode::GamePassThrough
        {
            self.shift_down = false;
            self.shift_tap_armed = false;
            return false;
        }

        if is_shift_vk(event.virtual_key) {
            if self.should_block_left_shift_toggle(event) {
                self.shift_down = false;
                self.shift_tap_armed = false;
                return false;
            }
            if !event.is_key_up {
                if !self.shift_down {
                    self.shift_down = true;
                    self.shift_down_at = Some(std::time::Instant::now());
                    self.shift_tap_armed =
                        (event.modifiers & (modifiers::CTRL | modifiers::ALT)) == 0;
                }
                return false;
            }
            let held_too_long = self
                .shift_down_at
                .is_some_and(|t| t.elapsed() > std::time::Duration::from_millis(550));
            if !held_too_long
                && self.shift_tap_armed
                && self.mode == InputMode::Chinese
                && !self.preedit.is_empty()
            {
                // Keep `shift_tap_armed` set so the immediately following `OnKeyUp` -> `Key`
                // commits raw preedit and toggles to English inside `handle_shift()`.
                return true;
            }
            let _ = self.handle_shift(event);
            return false;
        }

        if !event.is_key_up && (self.shift_down || self.shift_tap_armed) {
            self.shift_tap_armed = false;
        }

        self.would_consume_key(event)
    }

    /// Pure read-only predicate predicting whether `handle_key_at(event)` would
    /// consume `event`. Never mutates session state, quotes, habits, or composition.
    pub fn would_consume_key(&self, event: KeyEvent) -> bool {
        if self.is_password {
            return false;
        }
        if self.game_profile.is_some() && !self.in_game_chat {
            return false;
        }
        if self.mode == InputMode::GamePassThrough {
            return false;
        }

        if is_shift_vk(event.virtual_key) {
            if self.should_block_left_shift_toggle(event) {
                return false;
            }
            if !event.is_key_up {
                return false;
            }
            return self.shift_tap_armed && self.mode == InputMode::Chinese && !self.preedit.is_empty();
        }

        if self.in_game_chat {
            if is_right_alt_event(event) {
                return !event.is_key_up && (event.modifiers & modifiers::CTRL) == 0;
            }
            if !event.is_key_up {
                let ctrl_held = (event.modifiers & modifiers::CTRL) != 0;
                let alt_held = (event.modifiers & modifiers::ALT) != 0;
                if event.virtual_key == VK_SPACE && ctrl_held && !alt_held {
                    return true;
                }
                if self.preedit.is_empty() && !ctrl_held && !alt_held {
                    let auto_return = self
                        .game_profile
                        .as_ref()
                        .map(|p| p.auto_return_to_english_on_send)
                        .unwrap_or(true);
                    if (event.virtual_key == VK_RETURN && auto_return)
                        || event.virtual_key == VK_ESCAPE
                    {
                        return false;
                    }
                }
            }
        }

        if event.is_key_up || self.mode == InputMode::English {
            return false;
        }

        let ctrl_held = (event.modifiers & modifiers::CTRL) != 0;
        let alt_held = (event.modifiers & modifiers::ALT) != 0;
        let shift_held = (event.modifiers & modifiers::SHIFT) != 0;
        let caps_lock = (event.modifiers & modifiers::CAPS_LOCK) != 0;

        if !self.preedit.is_empty() && event.virtual_key == VK_DELETE && ctrl_held && !alt_held {
            return true;
        }
        if event.virtual_key == VK_OEM_PERIOD && ctrl_held && !alt_held && !shift_held {
            return true;
        }
        if ctrl_held || alt_held {
            return false;
        }
        if self.preedit.is_empty() && caps_lock {
            return false;
        }

        if self.preedit.is_empty() {
            if event.virtual_key == VK_BACK {
                return false;
            }
            if !shift_held && (0x30..=0x39).contains(&event.virtual_key) {
                return false;
            }
            if self.decoder_config.chinese_punctuation
                && self.last_committed_digit
                && ((!shift_held && event.virtual_key == VK_OEM_PERIOD)
                    || (shift_held && event.virtual_key == VK_OEM_1))
            {
                return true;
            }
            if self.decoder_config.chinese_punctuation
                && is_chinese_punctuation_vk(event.virtual_key, shift_held)
            {
                return true;
            }
            if !shift_held && (event.virtual_key == VK_OEM_2 || event.virtual_key == VK_OEM_PLUS) {
                return true;
            }
            if shift_held {
                // Korean 2-Set tense initials (Q/W/E/R/T/O/P) compose Hangul directly.
                if self.decoder_config.scheme == PinyinScheme::Korean2Set
                    && matches!(event.virtual_key, 0x51 | 0x57 | 0x45 | 0x52 | 0x54 | 0x4F | 0x50)
                {
                    return true;
                }
                return false;
            }
            return (0x41..=0x5A).contains(&event.virtual_key);
        }

        // Active `=` expression calculator
        if self.preedit.starts_with('=') {
            let is_calc_char = match event.virtual_key {
                0x30..=0x39 if !shift_held => true,
                0x60..=0x6F => true,
                0x35 | 0x36 | 0x38 | 0x39 | 0x30 if shift_held => true,
                VK_OEM_PLUS if shift_held => true,
                VK_OEM_MINUS | VK_OEM_2 | VK_OEM_PERIOD if !shift_held => true,
                _ => false,
            };
            if is_calc_char {
                return true;
            }
            return matches!(
                event.virtual_key,
                VK_BACK | VK_ESCAPE | VK_SPACE | VK_RETURN | VK_UP | VK_DOWN
            );
        }

        if self.preedit.starts_with('/') {
            if shift_held && event.virtual_key == VK_OEM_MINUS && self.is_slash_font_mode() {
                return true;
            }
            if !shift_held && event.virtual_key == VK_OEM_7 && self.is_slash_font_mode() {
                return true;
            }
            return match event.virtual_key {
                0x41..=0x5A | VK_LEFT | VK_RIGHT | VK_HOME | VK_END | VK_BACK | VK_DELETE
                | VK_ESCAPE | VK_RETURN | VK_SPACE | VK_UP | VK_DOWN | VK_OEM_MINUS | VK_PRIOR
                | VK_OEM_PLUS | VK_NEXT => true,
                0x31..=0x39 if !shift_held => true,
                0x30..=0x39 if !shift_held && self.is_slash_font_mode() => true,
                _ => false,
            };
        }

        // Active composition
        if is_url_or_email(&self.preedit) {
            return matches!(
                event.virtual_key,
                VK_SPACE | VK_RETURN | VK_BACK | VK_ESCAPE
            ) || vk_to_url_char(event.virtual_key, shift_held).is_some();
        }
        if shift_held && event.virtual_key == 0x32 {
            return true;
        }
        if shift_held
            && event.virtual_key == VK_OEM_1
            && (self.preedit.eq_ignore_ascii_case("http")
                || self.preedit.eq_ignore_ascii_case("https"))
        {
            return true;
        }
        if !shift_held && event.virtual_key == VK_OEM_PERIOD {
            return true;
        }
        if !shift_held
            && event.virtual_key == VK_OEM_1
            && self
                .decoder_config
                .scheme
                .accepts_preedit_char(';', self.preedit.len())
        {
            return true;
        }
        if self.preedit.contains('.') && !shift_held && event.virtual_key == VK_OEM_MINUS {
            return true;
        }

        match event.virtual_key {
            0x41..=0x5A | VK_LEFT | VK_RIGHT | VK_HOME | VK_END | VK_BACK | VK_DELETE
            | VK_ESCAPE | VK_RETURN | VK_SPACE | VK_UP | VK_DOWN | VK_OEM_MINUS | VK_PRIOR
            | VK_OEM_PLUS | VK_NEXT => true,
            VK_OEM_COMMA if !shift_held => true,
            0x30..=0x39 if !shift_held => true,
            _ => false,
        }
    }

    /// Processes a key event at an explicit Unix timestamp (for deterministic testing).
    pub fn handle_key_at(&mut self, event: KeyEvent, now_secs: u64) -> IpcResponse {
        // Password fields strictly bypass IME processing and learning.
        if self.is_password {
            self.shift_down = false;
            self.shift_tap_armed = false;
            self.ralt_down = false;
            self.last_committed_digit = false;
            return IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: self.mode,
            };
        }

        // Active game shield outside chat passes gameplay keys through with zero consumption
        // while monitoring console and chat-open virtual keys.
        if self.game_profile.is_some() && !self.in_game_chat {
            return self.handle_game_passthrough_key(event);
        }

        // Legacy explicit GamePassThrough mode without a game profile.
        if self.mode == InputMode::GamePassThrough {
            self.shift_down = false;
            self.shift_tap_armed = false;
            self.ralt_down = false;
            self.last_committed_digit = false;
            return IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: self.mode,
            };
        }

        // Single-tap Shift toggles between Chinese and English unless Left Shift toggle
        // is suppressed by the active game profile.
        if is_shift_vk(event.virtual_key) {
            if self.should_block_left_shift_toggle(event) {
                self.shift_down = false;
                self.shift_tap_armed = false;
                return self.passthrough();
            }
            return self.handle_shift(event);
        }

        // Any other key-down cancels a pending Shift tap (prevents Shift+A / Shift+[ from toggling).
        if !event.is_key_up && (self.shift_down || self.shift_tap_armed) {
            self.shift_tap_armed = false;
        }

        // Game chat controls: Right Alt / Ctrl+Space switch Chinese <-> English within chat;
        // empty-preedit Enter (when configured) and Esc pass through and exit chat immediately.
        if self.in_game_chat {
            if is_right_alt_event(event) {
                return self.handle_game_chat_right_alt(event);
            }
            if !event.is_key_up {
                let ctrl_held = (event.modifiers & modifiers::CTRL) != 0;
                let alt_held = (event.modifiers & modifiers::ALT) != 0;

                if event.virtual_key == VK_SPACE && ctrl_held && !alt_held {
                    return self.toggle_in_game_chat_mode();
                }

                if self.preedit.is_empty() && !ctrl_held && !alt_held {
                    let auto_return = self
                        .game_profile
                        .as_ref()
                        .map(|p| p.auto_return_to_english_on_send)
                        .unwrap_or(true);
                    if event.virtual_key == VK_RETURN && auto_return {
                        return self.exit_game_chat();
                    }
                    if event.virtual_key == VK_ESCAPE {
                        return self.exit_game_chat();
                    }
                }
            }
        }

        // Ignore key-up events for non-Shift keys.
        if event.is_key_up {
            return self.passthrough();
        }

        // English mode passes through all non-Shift keys.
        if self.mode == InputMode::English {
            self.last_committed_digit = false;
            return self.passthrough();
        }

        let ctrl_held = (event.modifiers & modifiers::CTRL) != 0;
        let alt_held = (event.modifiers & modifiers::ALT) != 0;
        let shift_held = (event.modifiers & modifiers::SHIFT) != 0;
        let caps_lock = (event.modifiers & modifiers::CAPS_LOCK) != 0;

        // Ctrl+Del while composing suppresses / deletes the currently selected candidate.
        if !self.preedit.is_empty() && event.virtual_key == VK_DELETE && ctrl_held && !alt_held {
            self.delete_selected_candidate(now_secs);
            return self.consumed(None);
        }

        // Ctrl+. toggles full-width Chinese punctuation <-> half-width English punctuation.
        if event.virtual_key == VK_OEM_PERIOD && ctrl_held && !alt_held && !shift_held {
            self.decoder_config.chinese_punctuation = !self.decoder_config.chinese_punctuation;
            return self.consumed(None);
        }

        // Other Ctrl/Alt chords always pass through (e.g. Ctrl+C, Ctrl+V, Alt+Tab).
        if ctrl_held || alt_held {
            self.last_committed_digit = false;
            return self.passthrough();
        }

        // Caps Lock with empty preedit passes through directly.
        if self.preedit.is_empty() && caps_lock {
            self.last_committed_digit = false;
            return self.passthrough();
        }

        // Empty-preedit handling: digits, Chinese punctuation, smart half-width `.` / `:`,
        // backspace-after-commit retraction, and starting composition.
        if self.preedit.is_empty() {
            return self.handle_empty_preedit_key(event, shift_held, now_secs);
        }

        // Active-composition handling.
        self.handle_composing_key(event, shift_held, now_secs)
    }

    fn handle_empty_preedit_key(
        &mut self,
        event: KeyEvent,
        shift_held: bool,
        now_secs: u64,
    ) -> IpcResponse {
        // Backspace immediately after commit triggers retraction penalty in HabitStore.
        if event.virtual_key == VK_BACK {
            self.last_committed_digit = false;
            if let Ok(mut h) = self.habits.lock() {
                let _ = h.record_backspace_retraction_at(now_secs);
            }
            return self.passthrough();
        }

        // Unshifted digits 0..=9 pass through and arm smart half-width '.' / ':'.
        if !shift_held && (0x30..=0x39).contains(&event.virtual_key) {
            self.last_committed_digit = true;
            self.last_committed_word = None;
            if let Ok(mut h) = self.habits.lock() {
                h.break_composition_chain();
                h.clear_retraction_window();
            }
            return self.passthrough();
        }

        // Smart half-width '.' or ':' immediately following a digit (e.g. `1.5`, `12:30`).
        if self.decoder_config.chinese_punctuation && self.last_committed_digit {
            if !shift_held && event.virtual_key == VK_OEM_PERIOD {
                self.last_committed_digit = false;
                return self.consumed(Some(".".to_owned()));
            }
            if shift_held && event.virtual_key == VK_OEM_1 {
                self.last_committed_digit = false;
                return self.consumed(Some(":".to_owned()));
            }
        }

        // Chinese punctuation mapping (including Shift+[ -> 「 and Shift+] -> 」).
        if self.decoder_config.chinese_punctuation {
            if let Some(punct) = self.map_chinese_punctuation(event.virtual_key, shift_held) {
                self.last_committed_digit = false;
                self.last_committed_word = None;
                if let Ok(mut h) = self.habits.lock() {
                    h.break_composition_chain();
                    h.clear_retraction_window();
                }
                return self.consumed(Some(punct.to_owned()));
            }
        }

        // Unshifted `=` opens inline expression calculator (`=1+2*3`).
        if !shift_held && event.virtual_key == VK_OEM_PLUS {
            self.last_committed_digit = false;
            if let Ok(mut h) = self.habits.lock() {
                h.clear_retraction_window();
            }
            self.insert_preedit_char('=');
            self.refresh_candidates(true, now_secs);
            return self.consumed(None);
        }

        // Unshifted `/` opens the inline symbols & special fonts palette.
        if !shift_held && event.virtual_key == VK_OEM_2 {
            self.last_committed_digit = false;
            if let Ok(mut h) = self.habits.lock() {
                h.clear_retraction_window();
            }
            self.insert_preedit_char('/');
            self.refresh_candidates(true, now_secs);
            return self.consumed(None);
        }

        // Shift + A..Z passes through when preedit is empty (preserves normal Shift+A chord behavior),
        // except Korean 2-Set tense initials (Q/W/E/R/T/O/P -> ㅃ/ㅉ/ㄸ/ㄲ/ㅆ/ㅒ/ㅖ).
        if shift_held {
            if self.decoder_config.scheme == PinyinScheme::Korean2Set
                && matches!(event.virtual_key, 0x51 | 0x57 | 0x45 | 0x52 | 0x54 | 0x4F | 0x50)
            {
                self.last_committed_digit = false;
                let ch = event.virtual_key as u8 as char;
                self.insert_preedit_char(ch);
                self.refresh_candidates(true, now_secs);
                return self.consumed(None);
            }
            self.last_committed_digit = false;
            return self.passthrough();
        }

        // Lowercase ASCII letter starts composition.
        if (0x41..=0x5A).contains(&event.virtual_key) {
            self.last_committed_digit = false;
            if let Ok(mut h) = self.habits.lock() {
                h.clear_retraction_window();
            }
            let ch = (event.virtual_key as u8 + 32) as char;
            self.insert_preedit_char(ch);
            self.refresh_candidates(true, now_secs);
            return self.consumed(None);
        }

        self.last_committed_digit = false;
        self.passthrough()
    }

    fn handle_calculator_key(
        &mut self,
        event: KeyEvent,
        shift_held: bool,
        now_secs: u64,
    ) -> IpcResponse {
        let ch = match event.virtual_key {
            0x30..=0x39 if !shift_held => Some(event.virtual_key as u8 as char),
            0x60..=0x69 => Some((b'0' + (event.virtual_key - 0x60) as u8) as char),
            0x35 if shift_held => Some('%'),
            0x36 if shift_held => Some('^'),
            0x38 if shift_held => Some('*'),
            0x39 if shift_held => Some('('),
            0x30 if shift_held => Some(')'),
            VK_OEM_PLUS if shift_held => Some('+'),
            VK_OEM_MINUS if !shift_held => Some('-'),
            VK_OEM_2 if !shift_held => Some('/'),
            VK_OEM_PERIOD if !shift_held => Some('.'),
            0x6A => Some('*'),
            0x6B => Some('+'),
            0x6D => Some('-'),
            0x6E => Some('.'),
            0x6F => Some('/'),
            _ => None,
        };
        if let Some(c) = ch {
            self.insert_preedit_char(c);
            self.refresh_candidates(true, now_secs);
            return self.consumed(None);
        }
        match event.virtual_key {
            VK_BACK => {
                self.remove_char_before_caret();
                if self.preedit.is_empty() {
                    self.clear_composition();
                } else {
                    self.refresh_candidates(true, now_secs);
                }
                self.consumed(None)
            }
            VK_ESCAPE => {
                self.clear_composition();
                self.consumed(None)
            }
            VK_SPACE | VK_RETURN => {
                let commit = self.commit_candidate_at(self.selected_on_page, now_secs);
                self.consumed(commit)
            }
            VK_UP => {
                self.move_selection(-1);
                self.consumed(None)
            }
            VK_DOWN => {
                self.move_selection(1);
                self.consumed(None)
            }
            _ => self.passthrough(),
        }
    }

    fn is_slash_font_mode(&self) -> bool {
        let Some(rest) = self.preedit.strip_prefix('/') else {
            return false;
        };
        if rest.is_empty() {
            return false;
        }
        let first = rest.as_bytes()[0].to_ascii_lowercase();
        (first == b'f' || first == b'z')
            && !rest.eq_ignore_ascii_case("fh")
            && !rest.eq_ignore_ascii_case("fuhao")
    }

    fn handle_slash_key(&mut self, event: KeyEvent, shift_held: bool, now_secs: u64) -> IpcResponse {
        if shift_held && event.virtual_key == VK_OEM_MINUS && self.is_slash_font_mode() {
            self.insert_preedit_char('_');
            self.refresh_candidates(true, now_secs);
            return self.consumed(None);
        }
        if !shift_held && event.virtual_key == VK_OEM_7 && self.is_slash_font_mode() {
            self.insert_preedit_char('\'');
            self.refresh_candidates(true, now_secs);
            return self.consumed(None);
        }
        match event.virtual_key {
            0x41..=0x5A => {
                let ch = if shift_held {
                    event.virtual_key as u8 as char
                } else {
                    (event.virtual_key as u8 + 32) as char
                };
                self.insert_preedit_char(ch);
                self.refresh_candidates(true, now_secs);
                self.consumed(None)
            }
            VK_LEFT => {
                if self.caret_pos > 1 {
                    self.caret_pos -= 1;
                }
                self.consumed(None)
            }
            VK_RIGHT => {
                let max_pos = self.preedit.chars().count();
                if self.caret_pos < max_pos {
                    self.caret_pos += 1;
                }
                self.consumed(None)
            }
            VK_HOME => {
                self.caret_pos = 1.min(self.preedit.chars().count());
                self.consumed(None)
            }
            VK_END => {
                self.caret_pos = self.preedit.chars().count();
                self.consumed(None)
            }
            VK_BACK => {
                self.remove_char_before_caret();
                if self.preedit.is_empty() {
                    self.clear_composition();
                } else {
                    self.refresh_candidates(true, now_secs);
                }
                self.consumed(None)
            }
            VK_DELETE => {
                self.remove_char_at_caret();
                if self.preedit.is_empty() {
                    self.clear_composition();
                } else {
                    self.refresh_candidates(true, now_secs);
                }
                self.consumed(None)
            }
            VK_ESCAPE => {
                self.clear_composition();
                self.consumed(None)
            }
            VK_RETURN => {
                let raw = std::mem::take(&mut self.preedit);
                self.clear_composition();
                self.last_committed_word = None;
                let text = if raw == "/" {
                    raw
                } else {
                    let body = raw.strip_prefix('/').unwrap_or(&raw);
                    crate::symbols_fonts::transform_special_font(body, self.decoder_config.special_font)
                };
                self.consumed(Some(text))
            }
            VK_SPACE => {
                let commit = self.commit_candidate_at(self.selected_on_page, now_secs);
                self.consumed(commit)
            }
            0x60..=0x69 if self.is_slash_font_mode() => {
                // Numpad digits always append to the styled text in /f font-style mode.
                let ch = (b'0' + (event.virtual_key - 0x60) as u8) as char;
                self.insert_preedit_char(ch);
                self.refresh_candidates(true, now_secs);
                self.consumed(None)
            }
            0x30 if !shift_held && self.is_slash_font_mode() => {
                self.insert_preedit_char('0');
                self.refresh_candidates(true, now_secs);
                self.consumed(None)
            }
            0x31..=0x39 if !shift_held => {
                let idx = (event.virtual_key - 0x31) as usize;
                let has_item = self.page_index * self.page_size + idx < self.candidates.len();
                if idx < self.page_size && has_item {
                    let commit = self.commit_candidate_at(idx, now_secs);
                    self.consumed(commit)
                } else if self.is_slash_font_mode() {
                    self.insert_preedit_char(event.virtual_key as u8 as char);
                    self.refresh_candidates(true, now_secs);
                    self.consumed(None)
                } else {
                    self.consumed(None)
                }
            }
            VK_UP => {
                self.move_selection(-1);
                self.consumed(None)
            }
            VK_DOWN => {
                self.move_selection(1);
                self.consumed(None)
            }
            VK_OEM_MINUS | VK_PRIOR => {
                self.change_page(-1);
                self.consumed(None)
            }
            VK_OEM_PLUS | VK_NEXT => {
                self.change_page(1);
                self.consumed(None)
            }
            _ => self.passthrough(),
        }
    }

    fn handle_composing_key(
        &mut self,
        event: KeyEvent,
        shift_held: bool,
        now_secs: u64,
    ) -> IpcResponse {
        if self.preedit.starts_with('=') {
            return self.handle_calculator_key(event, shift_held, now_secs);
        }

        if self.preedit.starts_with('/') {
            return self.handle_slash_key(event, shift_held, now_secs);
        }
        let url_mode = is_url_or_email(&self.preedit);

        // When preedit resembles a URL or email, Space/Enter commits raw ASCII verbatim
        // and URL/email characters append directly to preedit.
        if url_mode {
            match event.virtual_key {
                VK_SPACE | VK_RETURN => {
                    let raw = std::mem::take(&mut self.preedit);
                    self.clear_composition();
                    self.last_committed_word = None;
                    if let Ok(mut h) = self.habits.lock() {
                        h.break_composition_chain();
                        h.clear_retraction_window();
                    }
                    return self.consumed(Some(raw));
                }
                VK_BACK => {
                    self.preedit.pop();
                    if self.preedit.is_empty() {
                        self.clear_composition();
                    } else {
                        self.refresh_candidates(true, now_secs);
                    }
                    return self.consumed(None);
                }
                VK_ESCAPE => {
                    self.clear_composition();
                    return self.consumed(None);
                }
                _ => {
                    if let Some(ch) = vk_to_url_char(event.virtual_key, shift_held) {
                        self.preedit.push(ch);
                        self.refresh_candidates(true, now_secs);
                        return self.consumed(None);
                    }
                    return self.passthrough();
                }
            }
        }

        // Transitions into URL/email literal mode while composing:
        // - '@' (Shift+2)
        // - ':' (Shift+;) after "http" / "https"
        // - '.' (unshifted VK_OEM_PERIOD)
        if shift_held && event.virtual_key == 0x32 {
            self.preedit.push('@');
            self.refresh_candidates(true, now_secs);
            return self.consumed(None);
        }
        if shift_held
            && event.virtual_key == VK_OEM_1
            && (self.preedit.eq_ignore_ascii_case("http")
                || self.preedit.eq_ignore_ascii_case("https"))
        {
            self.preedit.push(':');
            self.refresh_candidates(true, now_secs);
            return self.consumed(None);
        }
        if !shift_held && event.virtual_key == VK_OEM_COMMA {
            self.change_page(-1);
            return self.consumed(None);
        }
        if !shift_held && event.virtual_key == VK_OEM_PERIOD {
            // Standard IME `.` page-next when multiple candidate pages exist and input
            // is not English/URL-like; otherwise append `.` so domains (`example.com`) work.
            let is_english_like = (self.decoder_config.mixed_english
                && self.decoder_config.scheme == PinyinScheme::FullPinyin
                && crate::english::looks_like_english(&self.preedit))
                || self.preedit.eq_ignore_ascii_case("www");
            if !self.preedit.contains('.')
                && !is_english_like
                && self.candidates.len() > self.page_size
            {
                self.change_page(1);
                return self.consumed(None);
            }
            self.preedit.push('.');
            self.refresh_candidates(true, now_secs);
            return self.consumed(None);
        }

        // Microsoft Shuangpin accepts ';' as the second key of a pair for final "ing".
        if !shift_held
            && event.virtual_key == VK_OEM_1
            && self
                .decoder_config
                .scheme
                .accepts_preedit_char(';', self.preedit.len())
        {
            self.insert_preedit_char(';');
            self.refresh_candidates(true, now_secs);
            return self.consumed(None);
        }

        // While preedit contains '.' (e.g. typing `example.com` or `site.cn`), allow digits/hyphens
        // as part of domain names when not selecting a candidate.
        if self.preedit.contains('.') {
            if !shift_held && event.virtual_key == VK_OEM_MINUS {
                self.preedit.push('-');
                self.refresh_candidates(true, now_secs);
                return self.consumed(None);
            }
        }

        match event.virtual_key {
            0x41..=0x5A => {
                // Keep both lowercase and uppercase letters inside preedit for mixed-case English
                // tokens (e.g. `GitHub`, `iPhone`, `Daimon`) instead of leaking to the host app.
                let ch = if shift_held {
                    event.virtual_key as u8 as char
                } else {
                    (event.virtual_key as u8 + 32) as char
                };
                self.insert_preedit_char(ch);
                self.refresh_candidates(true, now_secs);
                self.consumed(None)
            }
            VK_LEFT => {
                if self.caret_pos > 0 {
                    self.caret_pos -= 1;
                }
                self.consumed(None)
            }
            VK_RIGHT => {
                let max_pos = self.preedit.chars().count();
                if self.caret_pos < max_pos {
                    self.caret_pos += 1;
                }
                self.consumed(None)
            }
            VK_HOME => {
                self.caret_pos = 0;
                self.consumed(None)
            }
            VK_END => {
                self.caret_pos = self.preedit.chars().count();
                self.consumed(None)
            }
            VK_BACK => {
                self.remove_char_before_caret();
                if self.preedit.is_empty() {
                    self.clear_composition();
                } else {
                    self.refresh_candidates(true, now_secs);
                }
                self.consumed(None)
            }
            VK_DELETE => {
                self.remove_char_at_caret();
                if self.preedit.is_empty() {
                    self.clear_composition();
                } else {
                    self.refresh_candidates(true, now_secs);
                }
                self.consumed(None)
            }
            VK_ESCAPE => {
                self.clear_composition();
                self.consumed(None)
            }
            VK_RETURN => {
                let raw = std::mem::take(&mut self.preedit);
                if !self.is_password && !raw.is_empty() {
                    if let Ok(mut h) = self.habits.lock() {
                        h.record_english_commit(&raw, &raw, now_secs);
                        h.break_composition_chain();
                    }
                }
                self.clear_composition();
                self.last_committed_word = None;
                let committed = if self.decoder_config.special_font
                    != crate::symbols_fonts::SpecialFontStyle::Normal
                {
                    crate::symbols_fonts::transform_special_font(
                        &raw,
                        self.decoder_config.special_font,
                    )
                } else {
                    raw
                };
                let committed = self.apply_auto_spacing(committed);
                self.consumed(Some(committed))
            }
            VK_SPACE => {
                let commit = self.commit_candidate_at(self.selected_on_page, now_secs);
                self.consumed(commit)
            }
            0x30..=0x39 if !shift_held => {
                if event.virtual_key == 0x30 {
                    self.insert_preedit_char('0');
                    self.refresh_candidates(true, now_secs);
                    return self.consumed(None);
                }
                let idx = (event.virtual_key - 0x31) as usize;
                let has_item = self.page_index * self.page_size + idx < self.candidates.len();
                let english_pref = self.decoder_config.mixed_english
                    && crate::english::looks_like_english(&self.preedit)
                    && !has_item;
                if idx >= self.page_size || english_pref {
                    let ch = event.virtual_key as u8 as char;
                    self.insert_preedit_char(ch);
                    self.refresh_candidates(true, now_secs);
                    self.consumed(None)
                } else {
                    let commit = self.commit_candidate_at(idx, now_secs);
                    self.consumed(commit)
                }
            }
            VK_UP => {
                self.move_selection(-1);
                self.consumed(None)
            }
            VK_DOWN => {
                self.move_selection(1);
                self.consumed(None)
            }
            VK_OEM_MINUS | VK_PRIOR => {
                self.change_page(-1);
                self.consumed(None)
            }
            VK_OEM_PLUS | VK_NEXT => {
                self.change_page(1);
                self.consumed(None)
            }
            _ => self.passthrough(),
        }
    }

    fn handle_game_passthrough_key(&mut self, event: KeyEvent) -> IpcResponse {
        self.shift_down = false;
        self.shift_tap_armed = false;
        self.ralt_down = false;
        self.last_committed_digit = false;
        self.mode = InputMode::GamePassThrough;

        if !event.is_key_up {
            let ctrl_held = (event.modifiers & modifiers::CTRL) != 0;
            let alt_held = (event.modifiers & modifiers::ALT) != 0;

            let (is_console_vk, is_chat_open_vk) = match self.game_profile.as_ref() {
                Some(profile) => (
                    profile.console_vks.contains(&event.virtual_key),
                    profile.chat_open_vks.contains(&event.virtual_key),
                ),
                None => (false, false),
            };

            if !ctrl_held && !alt_held && is_console_vk {
                self.in_game_console = !self.in_game_console;
            } else if self.in_game_console && event.virtual_key == VK_ESCAPE {
                self.in_game_console = false;
            } else if !self.in_game_console && !ctrl_held && !alt_held && is_chat_open_vk {
                self.in_game_chat = true;
                self.mode = InputMode::Chinese;
            }
        }

        IpcResponse::StateUpdate {
            consume: false,
            commit_text: None,
            composition: None,
            mode: self.mode,
        }
    }

    fn should_block_left_shift_toggle(&self, event: KeyEvent) -> bool {
        self.game_profile
            .as_ref()
            .map(|p| p.block_left_shift_toggle && is_left_shift_event(event))
            .unwrap_or(false)
    }

    fn handle_game_chat_right_alt(&mut self, event: KeyEvent) -> IpcResponse {
        if event.is_key_up {
            self.ralt_down = false;
            return self.passthrough();
        }
        if (event.modifiers & modifiers::CTRL) != 0 {
            return self.passthrough();
        }
        if self.ralt_down {
            return self.consumed(None);
        }
        self.ralt_down = true;
        self.toggle_in_game_chat_mode()
    }

    fn toggle_in_game_chat_mode(&mut self) -> IpcResponse {
        let mut commit_text = None;
        self.mode = match self.mode {
            InputMode::Chinese => {
                if !self.preedit.is_empty() {
                    commit_text = Some(std::mem::take(&mut self.preedit));
                    self.clear_composition();
                    self.last_committed_digit = false;
                    self.last_committed_word = None;
                    if let Ok(mut h) = self.habits.lock() {
                        h.break_composition_chain();
                        h.clear_retraction_window();
                    }
                }
                InputMode::English
            }
            InputMode::English | InputMode::GamePassThrough => InputMode::Chinese,
        };

        IpcResponse::StateUpdate {
            consume: true,
            commit_text,
            composition: self.build_composition(),
            mode: self.mode,
        }
    }

    fn exit_game_chat(&mut self) -> IpcResponse {
        self.in_game_chat = false;
        self.mode = InputMode::GamePassThrough;
        self.clear_composition();
        self.shift_down = false;
        self.shift_tap_armed = false;
        self.ralt_down = false;
        self.last_committed_digit = false;
        self.last_committed_word = None;
        if let Ok(mut h) = self.habits.lock() {
            h.break_composition_chain();
            h.clear_retraction_window();
        }
        IpcResponse::StateUpdate {
            consume: false,
            commit_text: None,
            composition: None,
            mode: InputMode::GamePassThrough,
        }
    }

    fn handle_shift(&mut self, event: KeyEvent) -> IpcResponse {
        if !event.is_key_up {
            // Ignore OS auto-repeat key-down events while Shift is already held.
            if !self.shift_down {
                self.shift_down = true;
                self.shift_down_at = Some(std::time::Instant::now());
                self.shift_tap_armed =
                    (event.modifiers & (modifiers::CTRL | modifiers::ALT)) == 0;
            }
            return self.passthrough();
        }

        self.shift_down = false;
        let held_too_long = self
            .shift_down_at
            .take()
            .is_some_and(|t| t.elapsed() > std::time::Duration::from_millis(550));
        let should_toggle = self.shift_tap_armed && !held_too_long;
        self.shift_tap_armed = false;

        if !should_toggle {
            return self.passthrough();
        }

        let mut commit_text = None;
        let mut consume = false;

        self.mode = match self.mode {
            InputMode::Chinese => {
                if !self.preedit.is_empty() {
                    // M2 fix: when preedit is active, pure Shift tap commits raw preedit
                    // with `consume: true` so TSF commits cleanly on OnKeyUp.
                    commit_text = Some(std::mem::take(&mut self.preedit));
                    self.clear_composition();
                    self.last_committed_digit = false;
                    self.last_committed_word = None;
                    if let Ok(mut h) = self.habits.lock() {
                        h.break_composition_chain();
                        h.clear_retraction_window();
                    }
                    consume = true;
                }
                InputMode::English
            }
            InputMode::English => InputMode::Chinese,
            InputMode::GamePassThrough => InputMode::GamePassThrough,
        };

        IpcResponse::StateUpdate {
            consume,
            commit_text,
            composition: self.build_composition(),
            mode: self.mode,
        }
    }

    fn delete_selected_candidate(&mut self, now_secs: u64) {
        let global_idx = self.page_index * self.page_size + self.selected_on_page;
        let Some(cand) = self.candidates.get(global_idx).cloned() else {
            return;
        };
        if let Ok(mut h) = self.habits.lock() {
            h.demote_or_delete(&cand.compact_key, &cand.text);
        }
        self.refresh_candidates(false, now_secs);
    }

    fn refresh_candidates(&mut self, reset_selection: bool, now_secs: u64) {
        if self.preedit.is_empty() {
            self.clear_composition();
            return;
        }

        if self.preedit.starts_with('=') {
            self.formatted_preedit = self.preedit.clone();
            self.candidates = crate::quick_tools::decode_calculator(&self.preedit);
            self.page_index = 0;
            self.selected_on_page = 0;
            return;
        }

        if self.preedit.starts_with('/') {
            let result = crate::symbols_fonts::decode_slash_command(&self.preedit);
            self.formatted_preedit = result.formatted_preedit;
            self.candidates = result.candidates;
            if reset_selection {
                self.page_index = 0;
                self.selected_on_page = 0;
            } else {
                let max_page = self.total_pages().saturating_sub(1);
                self.page_index = self.page_index.min(max_page);
                let page_len = self.current_page_len();
                self.selected_on_page = if page_len == 0 {
                    0
                } else {
                    self.selected_on_page.min(page_len - 1)
                };
            }
            return;
        }

        if is_url_or_email(&self.preedit) {
            self.formatted_preedit = self.preedit.clone();
            self.candidates = vec![DecodedCandidate {
                text: self.preedit.clone(),
                matched_len: self.preedit.len(),
                syllables: String::new(),
                compact_key: String::new(),
                score: 0,
                comment: None,
                has_abbrev: false,
                is_typo: false,
            }];
            self.page_index = 0;
            self.selected_on_page = 0;
            return;
        }

        // If user typed `<pinyin>.` (e.g. `nihao.`), decode the stem and append `。` as top candidate
        // while keeping the raw `.` in preedit so continuing to `.com`/`.cn`/`.org` seamlessly enters URL mode.
        let trailing_period = self.preedit.ends_with('.') && self.preedit.len() > 1;
        let decode_input = if trailing_period {
            &self.preedit[..self.preedit.len() - 1]
        } else {
            &self.preedit
        };

        let dict_arc = {
            let guard = self.dict.read().expect("dict rwlock poisoned");
            Arc::clone(&guard)
        };
        let view = dict_arc.view();
        let habits_guard = self.habits.lock().ok();
        let result: DecodeResult = LatticeDecoder::decode(
            &view,
            habits_guard.as_deref(),
            self.last_committed_word.as_deref(),
            decode_input,
            now_secs,
            &self.decoder_config,
        );
        drop(habits_guard);

        if trailing_period {
            self.formatted_preedit = self.preedit.clone();
            self.candidates = result
                .candidates
                .into_iter()
                .map(|mut c| {
                    if c.matched_len == decode_input.len() {
                        c.text.push('。');
                        c.matched_len = self.preedit.len();
                    }
                    c
                })
                .collect();
        } else {
            self.formatted_preedit = result.formatted_preedit;
            self.candidates = result.candidates;
            // Surface inline date/time snippets on page 1 without displacing top Chinese matches.
            if self.decoder_config.scheme == PinyinScheme::FullPinyin
                && matches!(decode_input, "rq" | "sj")
            {
                let dt = crate::quick_tools::current_local_time();
                let extra = crate::quick_tools::date_time_candidates(decode_input, decode_input.len(), dt);
                let mut insert_at = self.candidates.len().min(self.page_size.saturating_sub(3).clamp(1, 3));
                for item in extra {
                    if !self.candidates.iter().any(|c| c.text == item.text) {
                        self.candidates.insert(insert_at, item);
                        insert_at += 1;
                    }
                }
            }
        }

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

    fn commit_candidate_at(&mut self, index_on_page: usize, now_secs: u64) -> Option<String> {
        let global_idx = self.page_index * self.page_size + index_on_page;
        if let Some(m) = self.candidates.get(global_idx).cloned() {
            let is_slash = self.preedit.starts_with('/');
            let consume_len = m.matched_len.min(self.preedit.len());
            let is_recommendation = m.comment.as_deref() == Some("荐");
            if !self.is_password && !is_slash {
                if is_recommendation {
                    if !m.syllables.is_empty() && !m.compact_key.is_empty() {
                        if let Ok(mut h) = self.habits.lock() {
                            h.record_commit_at(
                                &m.compact_key,
                                &m.syllables,
                                &m.text,
                                self.last_committed_word.as_deref(),
                                now_secs,
                            );
                        }
                    }
                    // Preserve chained next-word prediction across consecutive commits.
                    self.last_committed_word = Some(m.text.clone());
                } else if !m.syllables.is_empty() && !m.compact_key.is_empty() {
                    if let Ok(mut h) = self.habits.lock() {
                        h.record_commit_at(
                            &m.compact_key,
                            &m.syllables,
                            &m.text,
                            self.last_committed_word.as_deref(),
                            now_secs,
                        );
                    }
                    self.last_committed_word = Some(m.text.clone());
                } else if !m.compact_key.is_empty() {
                    if let Ok(mut h) = self.habits.lock() {
                        h.record_english_commit(&m.compact_key, &m.text, now_secs);
                        h.break_composition_chain();
                    }
                    self.last_committed_word = None;
                }
            }

            if consume_len >= self.preedit.len() {
                if !self.segmented_text.is_empty() && !self.is_password && !is_slash {
                    self.segmented_text.push_str(&m.text);
                    let seg_syl = if !m.syllables.is_empty() {
                        m.syllables.as_str()
                    } else {
                        m.compact_key.as_str()
                    };
                    if !seg_syl.is_empty() {
                        self.segmented_syllables.push(seg_syl.to_owned());
                    }
                    let joined_syl = self.segmented_syllables.join(" ");
                    let compact: String = self
                        .segmented_syllables
                        .iter()
                        .flat_map(|s| s.split_whitespace())
                        .collect();
                    let full_phrase = std::mem::take(&mut self.segmented_text);
                    self.segmented_syllables.clear();
                    if let Ok(mut h) = self.habits.lock() {
                        h.record_segmented_phrase(&compact, &joined_syl, &full_phrase, now_secs);
                    }
                }
                self.clear_composition();
            } else {
                if !self.is_password && !is_slash {
                    self.segmented_text.push_str(&m.text);
                    let seg_syl = if !m.syllables.is_empty() {
                        m.syllables.as_str()
                    } else {
                        m.compact_key.as_str()
                    };
                    if !seg_syl.is_empty() {
                        self.segmented_syllables.push(seg_syl.to_owned());
                    }
                }
                self.preedit.drain(..consume_len);
                self.caret_pos = self.preedit.chars().count();
                self.refresh_candidates(true, now_secs);
            }
            Some(self.apply_auto_spacing(m.text))
        } else if self.candidates.is_empty() && index_on_page == 0 {
            let raw = std::mem::take(&mut self.preedit);
            if !self.is_password && !raw.is_empty() {
                if let Ok(mut h) = self.habits.lock() {
                    h.record_english_commit(&raw, &raw, now_secs);
                    h.break_composition_chain();
                }
            }
            self.clear_composition();
            self.last_committed_word = None;
            Some(self.apply_auto_spacing(raw))
        } else {
            None
        }
    }

    fn map_chinese_punctuation(&mut self, vk: u16, shift_held: bool) -> Option<&'static str> {
        if shift_held {
            match vk {
                VK_OEM_4 => Some("「"),
                VK_OEM_6 => Some("」"),
                VK_OEM_1 => Some("："),
                VK_OEM_2 => Some("？"),
                0x31 => Some("！"),
                0x34 => Some("￥"),
                0x36 => Some("……"),
                0x39 => Some("（"),
                0x30 => Some("）"),
                VK_OEM_COMMA => Some("《"),
                VK_OEM_PERIOD => Some("》"),
                VK_OEM_MINUS => Some("——"),
                VK_OEM_3 => Some("～"),
                VK_OEM_7 => {
                    let q = if self.open_double_quote { "“" } else { "”" };
                    self.open_double_quote = !self.open_double_quote;
                    Some(q)
                }
                _ => None,
            }
        } else {
            match vk {
                VK_OEM_COMMA => Some("，"),
                VK_OEM_PERIOD => Some("。"),
                VK_OEM_1 => Some("；"),
                VK_OEM_4 => Some("【"),
                VK_OEM_6 => Some("】"),
                VK_OEM_5 => Some("、"),
                VK_OEM_3 => Some("·"),
                VK_OEM_7 => {
                    let q = if self.open_single_quote { "‘" } else { "’" };
                    self.open_single_quote = !self.open_single_quote;
                    Some(q)
                }
                _ => None,
            }
        }
    }

    fn move_selection(&mut self, delta: isize) {
        let total = self.candidates.len();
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
        if self.candidates.is_empty() {
            0
        } else {
            self.candidates.len().div_ceil(self.page_size)
        }
    }

    fn current_page_len(&self) -> usize {
        let start = self.page_index * self.page_size;
        if start >= self.candidates.len() {
            0
        } else {
            (self.candidates.len() - start).min(self.page_size)
        }
    }

    fn clear_composition(&mut self) {
        self.preedit.clear();
        self.formatted_preedit.clear();
        self.caret_pos = 0;
        self.candidates.clear();
        self.page_index = 0;
        self.selected_on_page = 0;
        self.segmented_syllables.clear();
        self.segmented_text.clear();
    }

    fn insert_preedit_char(&mut self, ch: char) {
        let len = self.preedit.chars().count();
        let clamped = self.caret_pos.min(len);
        let byte_idx = char_to_byte_idx(&self.preedit, clamped);
        self.preedit.insert(byte_idx, ch);
        self.caret_pos = clamped + 1;
    }

    fn remove_char_before_caret(&mut self) {
        if self.caret_pos == 0 {
            return;
        }
        let len = self.preedit.chars().count();
        let pos = self.caret_pos.min(len);
        let start = char_to_byte_idx(&self.preedit, pos - 1);
        let end = char_to_byte_idx(&self.preedit, pos);
        self.preedit.replace_range(start..end, "");
        self.caret_pos = pos - 1;
    }

    fn remove_char_at_caret(&mut self) {
        let len = self.preedit.chars().count();
        if self.caret_pos >= len {
            return;
        }
        let start = char_to_byte_idx(&self.preedit, self.caret_pos);
        let end = char_to_byte_idx(&self.preedit, self.caret_pos + 1);
        self.preedit.replace_range(start..end, "");
    }

    fn build_composition(&self) -> Option<CompositionState> {
        if self.preedit.is_empty() {
            return None;
        }
        let start = self.page_index * self.page_size;
        let end = (start + self.page_size).min(self.candidates.len());
        let candidates = if start < end {
            self.candidates[start..end]
                .iter()
                .map(|m| CandidateItem {
                    text: m.text.clone(),
                    comment: m.comment.clone(),
                })
                .collect()
        } else {
            Vec::new()
        };

        let display_preedit = if self.formatted_preedit.is_empty() {
            self.preedit.clone()
        } else {
            self.formatted_preedit.clone()
        };
        let display_caret = map_raw_caret_to_display(&display_preedit, self.caret_pos);

        Some(CompositionState {
            preedit: display_preedit,
            caret_pos: display_caret.min(u16::MAX as usize) as u16,
            candidates,
            selected: self.selected_on_page as u16,
            page_index: self.page_index as u16,
            total_candidates: self.candidates.len().min(u16::MAX as usize) as u16,
            page_size: self.page_size.clamp(1, 9) as u8,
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

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(idx, _)| idx)
        .unwrap_or(s.len())
}

/// Maps a raw character caret index (excluding inserted syllable separators `'`)
/// onto the formatted display preedit character offset.
fn map_raw_caret_to_display(display: &str, raw_caret: usize) -> usize {
    if raw_caret == 0 {
        return 0;
    }
    let mut seen_raw = 0usize;
    for (display_idx, ch) in display.chars().enumerate() {
        if ch == '\'' {
            continue;
        }
        if seen_raw == raw_caret {
            return display_idx;
        }
        seen_raw += 1;
    }
    display.chars().count()
}

fn char_spacing_class(ch: char) -> u8 {
    if ch.is_ascii_alphanumeric() {
        1
    } else if ('\u{4E00}'..='\u{9FFF}').contains(&ch)
        || ('\u{3400}'..='\u{4DBF}').contains(&ch)
        || ('\u{F900}'..='\u{FAFF}').contains(&ch)
    {
        2
    } else {
        0
    }
}

fn is_chinese_punctuation_vk(vk: u16, shift_held: bool) -> bool {
    if shift_held {
        matches!(
            vk,
            VK_OEM_4
                | VK_OEM_6
                | VK_OEM_1
                | VK_OEM_2
                | 0x31
                | 0x34
                | 0x36
                | 0x39
                | 0x30
                | VK_OEM_COMMA
                | VK_OEM_PERIOD
                | VK_OEM_MINUS
                | VK_OEM_3
                | VK_OEM_7
        )
    } else {
        matches!(
            vk,
            VK_OEM_COMMA
                | VK_OEM_PERIOD
                | VK_OEM_1
                | VK_OEM_4
                | VK_OEM_6
                | VK_OEM_5
                | VK_OEM_3
                | VK_OEM_7
        )
    }
}

fn is_shift_vk(vk: u16) -> bool {
    matches!(vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT)
}

fn is_left_shift_event(event: KeyEvent) -> bool {
    event.virtual_key == VK_LSHIFT
        || (event.virtual_key == VK_SHIFT && (event.scan_code & 0xFF) == SCAN_LSHIFT)
}

fn is_right_alt_event(event: KeyEvent) -> bool {
    event.virtual_key == VK_RMENU
        || (event.virtual_key == VK_MENU && event.scan_code == SCAN_RALT)
}

fn vk_to_url_char(vk: u16, shift: bool) -> Option<char> {
    match vk {
        0x41..=0x5A => {
            let b = vk as u8;
            Some(if shift { b as char } else { (b + 32) as char })
        }
        0x30..=0x39 => {
            if !shift {
                Some(vk as u8 as char)
            } else {
                match vk {
                    0x32 => Some('@'),
                    0x33 => Some('#'),
                    0x35 => Some('%'),
                    0x37 => Some('&'),
                    _ => None,
                }
            }
        }
        VK_OEM_PERIOD if !shift => Some('.'),
        VK_OEM_1 if shift => Some(':'),
        VK_OEM_2 => Some(if shift { '?' } else { '/' }),
        VK_OEM_MINUS => Some(if shift { '_' } else { '-' }),
        VK_OEM_PLUS => Some(if shift { '+' } else { '=' }),
        VK_OEM_3 if shift => Some('~'),
        _ => None,
    }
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

    fn key_down_mod(vk: u16, mods: u8) -> KeyEvent {
        KeyEvent {
            virtual_key: vk,
            scan_code: 0,
            modifiers: mods,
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
            let (vk, mods) = match b {
                b'a'..=b'z' => (b.to_ascii_uppercase() as u16, 0),
                b'A'..=b'Z' => (b as u16, modifiers::SHIFT),
                b'0'..=b'9' => (b as u16, 0),
                b'.' => (VK_OEM_PERIOD, 0),
                b':' => (VK_OEM_1, modifiers::SHIFT),
                b';' => (VK_OEM_1, 0),
                b'/' => (VK_OEM_2, 0),
                b'@' => (0x32, modifiers::SHIFT),
                b'-' => (VK_OEM_MINUS, 0),
                b'_' => (VK_OEM_MINUS, modifiers::SHIFT),
                _ => panic!("unsupported test char: {}", b as char),
            };
            let resp = session.handle_key(key_down_mod(vk, mods));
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
                assert_eq!(comp.preedit, "ni'hao");
                assert_eq!(comp.candidates[0].text, "你好");
            }
            other => panic!("unexpected response: {other:?}"),
        }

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
    fn shift_tap_with_preedit_consumes_and_commits_raw_ascii_on_keyup() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex, InputMode::Chinese);
        type_ascii(&mut session, "nihao");

        let down = session.handle_key(KeyEvent {
            virtual_key: VK_LSHIFT,
            scan_code: 0x2A,
            modifiers: modifiers::SHIFT,
            is_key_up: false,
        });
        assert!(matches!(down, IpcResponse::StateUpdate { consume: false, .. }));

        let up = session.handle_key(key_up(VK_LSHIFT));
        assert_eq!(
            up,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("nihao".to_owned()),
                composition: None,
                mode: InputMode::English,
            }
        );
    }

    #[test]
    fn shift_tap_toggles_mode_but_chord_does_not() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex, InputMode::Chinese);

        let _ = session.handle_key(KeyEvent {
            virtual_key: VK_LSHIFT,
            scan_code: 0x2A,
            modifiers: modifiers::SHIFT,
            is_key_up: false,
        });
        let up = session.handle_key(key_up(VK_LSHIFT));
        assert_eq!(
            up,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::English,
            }
        );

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
    fn smart_half_width_decimal_time_and_chinese_punctuation() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex, InputMode::Chinese);

        // `1.5`: digit passes through, '.' immediately after digit commits half-width "."
        let one = session.handle_key(key_down(0x31));
        assert!(matches!(one, IpcResponse::StateUpdate { consume: false, .. }));
        let dot = session.handle_key(key_down(VK_OEM_PERIOD));
        assert_eq!(
            dot,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some(".".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        let five = session.handle_key(key_down(0x35));
        assert!(matches!(five, IpcResponse::StateUpdate { consume: false, .. }));

        // `12:30`: ':' immediately after digit commits half-width ":"
        let _ = session.handle_key(key_down(0x31));
        let _ = session.handle_key(key_down(0x32));
        let colon = session.handle_key(key_down_mod(VK_OEM_1, modifiers::SHIFT));
        assert_eq!(
            colon,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some(":".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // Without preceding digit, '.' -> '。', ':' -> '：', Shift+[ -> '「', Shift+] -> '」'
        let _ = session.handle_key(key_down(VK_SPACE));
        assert_eq!(
            session.handle_key(key_down(VK_OEM_PERIOD)),
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("。".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        assert_eq!(
            session.handle_key(key_down_mod(VK_OEM_4, modifiers::SHIFT)),
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("「".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        assert_eq!(
            session.handle_key(key_down_mod(VK_OEM_6, modifiers::SHIFT)),
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("」".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
    }

    #[test]
    fn url_and_email_preedits_commit_verbatim_ascii_on_space_and_enter() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex, InputMode::Chinese);

        // https://example.com + Space
        type_ascii(&mut session, "https://example.com");
        let resp = session.handle_key(key_down(VK_SPACE));
        assert_eq!(
            resp,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("https://example.com".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // www.rust.org + Enter
        type_ascii(&mut session, "www.rust.org");
        let resp2 = session.handle_key(key_down(VK_RETURN));
        assert_eq!(
            resp2,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("www.rust.org".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // user@daimon.cn + Space
        type_ascii(&mut session, "user@daimon.cn");
        let resp3 = session.handle_key(key_down(VK_SPACE));
        assert_eq!(
            resp3,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("user@daimon.cn".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
    }

    #[test]
    fn ctrl_del_and_backspace_retraction_work_in_session() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex, InputMode::Chinese);

        // Ctrl+Del suppresses the selected candidate (`你好`).
        type_ascii(&mut session, "nihao");
        let del = session.handle_key_at(key_down_mod(VK_DELETE, modifiers::CTRL), 1_000);
        match del {
            IpcResponse::StateUpdate {
                consume: true,
                composition: Some(comp),
                ..
            } => {
                assert_ne!(comp.candidates[0].text, "你好");
                assert!(!comp.candidates.iter().any(|c| c.text == "你好"));
            }
            other => panic!("unexpected Ctrl+Del response: {other:?}"),
        }
        let _ = session.handle_key_at(key_down(VK_ESCAPE), 1_001);

        // Commit the new top candidate then immediately press Backspace -> retraction penalty applied.
        type_ascii(&mut session, "nihao");
        let commit = session.handle_key_at(key_down(VK_SPACE), 1_010);
        let committed_text = match commit {
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some(t),
                ..
            } => {
                assert_ne!(t, "你好");
                t
            }
            other => panic!("expected committed candidate, got {other:?}"),
        };
        let bs = session.handle_key_at(key_down(VK_BACK), 1_011);
        assert!(matches!(bs, IpcResponse::StateUpdate { consume: false, .. }));
        let boost = session
            .habits()
            .lock()
            .unwrap()
            .unigram_boost("nihao", &committed_text, 1_012);
        assert!(boost < 0, "expected negative retraction boost, got {boost}");
    }

    #[test]
    fn session_auto_word_formation_and_all_shuangpin_schemes_work_end_to_end() {
        let lex = Arc::new(Lexicon::starter());
        let mut session = InputSession::new(lex, InputMode::Chinese);

        // Type "da" -> "大" + "ming" -> "明" twice consecutively to trigger auto word formation.
        for round in 0..2u64 {
            let base = 5_000 + round * 100;
            type_ascii(&mut session, "da");
            let c1 = session.handle_key_at(key_down(VK_SPACE), base);
            assert!(matches!(
                c1,
                IpcResponse::StateUpdate {
                    commit_text: Some(ref t),
                    ..
                } if t == "大"
            ));
            type_ascii(&mut session, "ming");
            let c2 = session.handle_key_at(key_down(VK_SPACE), base + 2);
            assert!(matches!(
                c2,
                IpcResponse::StateUpdate {
                    commit_text: Some(ref t),
                    ..
                } if t == "明"
            ));
            // Break chain with Chinese punctuation between rounds.
            let _ = session.handle_key_at(key_down(VK_OEM_COMMA), base + 4);
        }

        // Now "daming" should decode directly to the auto-formed word "大明".
        type_ascii(&mut session, "daming");
        let resp = session.handle_key_at(key_down(VK_SPACE), 5_500);
        assert_eq!(
            resp,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("大明".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // Verify Xiaohe & Ziranma schemes directly through InputSession.
        session.set_scheme(PinyinScheme::Xiaohe);
        type_ascii(&mut session, "nihc");
        assert_eq!(
            session.handle_key(key_down(VK_SPACE)),
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("你好".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        session.set_scheme(PinyinScheme::Ziranma);
        type_ascii(&mut session, "nihk");
        assert_eq!(
            session.handle_key(key_down(VK_SPACE)),
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("你好".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
    }

    #[test]
    fn password_field_strictly_passes_through_with_zero_learning() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex.clone(), InputMode::Chinese);
        session.handle_focus_changed(true, true);
        assert!(session.is_password());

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

        // Zero habit learning or last_commit recorded in password fields.
        assert!(session.habits().lock().unwrap().last_commit().is_none());
        assert_eq!(session.habits().lock().unwrap().learned_word_count(), 0);

        // GamePassThrough also never consumes or toggles.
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
    }

    #[test]
    fn selection_and_paging_navigate_candidates() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex, InputMode::Chinese);
        type_ascii(&mut session, "shi");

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
    fn microsoft_shuangpin_semicolon_works_in_session() {
        let lex = Arc::new(Lexicon::new());
        let mut session = InputSession::new(lex, InputMode::Chinese);
        session.set_scheme(PinyinScheme::Microsoft);
        session.set_app_name("notepad.exe");
        assert_eq!(session.app_name(), Some("notepad.exe"));

        type_ascii(&mut session, "p;mu");
        let resp = session.handle_key(key_down(VK_SPACE));
        assert_eq!(
            resp,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("屏幕".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
    }

    #[test]
    fn lexicon_contains_required_everyday_entries() {
        let lex = Lexicon::starter();
        assert!(lex.len() >= 300);
        for (py, expected) in [
            ("nihao", "你好"),
            ("zhongwen", "中文"),
            ("shurufa", "输入法"),
            ("youxi", "游戏"),
            ("diannao", "电脑"),
            ("xiexie", "谢谢"),
            ("meiwenti", "没问题"),
            ("yingxionglianmeng", "英雄联盟"),
            ("jiuzhidao", "就知道"),
            ("wanji", "玩机"),
        ] {
            let hits = lex.lookup(py);
            assert!(!hits.is_empty(), "missing entry for {py}");
            assert_eq!(hits[0].text, expected, "unexpected top candidate for {py}");
        }
    }

    fn test_game_registry() -> crate::game_profile::GameProfileRegistry {
        let mut reg = crate::game_profile::GameProfileRegistry::with_builtin_defaults();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("installer")
            .join("games.toml");
        let toml = std::fs::read_to_string(&path).expect("read installer/games.toml");
        reg.apply_toml_overrides(&toml);
        reg
    }

    #[test]
    fn cs2_full_gameplay_chat_and_return_loop() {
        let reg = test_game_registry();
        let cs2 = reg.find_by_exe("cs2.exe").expect("cs2 profile");

        let lex = Arc::new(Lexicon::starter());
        let mut session = InputSession::new(lex, InputMode::Chinese);
        session.set_game_profile(Some(cs2));

        assert!(session.is_game_shield_active());
        assert!(!session.in_game_chat());
        assert_eq!(session.mode(), InputMode::GamePassThrough);
        assert_eq!(session.game_profile().unwrap().exe_name, "cs2.exe");

        // WASD, digits, Space, and Ctrl pass through with zero consumption.
        for vk in [b'W' as u16, b'A' as u16, b'S' as u16, b'D' as u16, VK_SPACE, 0x31] {
            let r = session.handle_key(key_down(vk));
            assert_eq!(
                r,
                IpcResponse::StateUpdate {
                    consume: false,
                    commit_text: None,
                    composition: None,
                    mode: InputMode::GamePassThrough,
                }
            );
            let _ = session.handle_key(key_up(vk));
        }

        // Left Shift tap (both VK_LSHIFT and VK_SHIFT + scan_code 0x2A) is ignored.
        for (vk, sc) in [(VK_LSHIFT, 0x2A), (VK_SHIFT, 0x2A)] {
            let _ = session.handle_key(KeyEvent {
                virtual_key: vk,
                scan_code: sc,
                modifiers: modifiers::SHIFT,
                is_key_up: false,
            });
            let up = session.handle_key(KeyEvent {
                virtual_key: vk,
                scan_code: sc,
                modifiers: 0,
                is_key_up: true,
            });
            assert_eq!(
                up,
                IpcResponse::StateUpdate {
                    consume: false,
                    commit_text: None,
                    composition: None,
                    mode: InputMode::GamePassThrough,
                }
            );
        }

        // Press 'Y' (0x59) to open all-chat: key passes through and mode switches to Chinese.
        let open_y = session.handle_key(key_down(b'Y' as u16));
        assert_eq!(
            open_y,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        assert!(session.in_game_chat());
        let _ = session.handle_key(key_up(b'Y' as u16));

        // Left Shift tap inside chat is also blocked from toggling Chinese -> English.
        let _ = session.handle_key(KeyEvent {
            virtual_key: VK_SHIFT,
            scan_code: 0x2A,
            modifiers: modifiers::SHIFT,
            is_key_up: false,
        });
        let lshift_up = session.handle_key(KeyEvent {
            virtual_key: VK_SHIFT,
            scan_code: 0x2A,
            modifiers: 0,
            is_key_up: true,
        });
        assert_eq!(
            lshift_up,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        assert!(session.in_game_chat());

        // Type "nihao" + Space -> commits "你好" while staying in game chat.
        type_ascii(&mut session, "nihao");
        let commit = session.handle_key(key_down(VK_SPACE));
        assert_eq!(
            commit,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("你好".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        let _ = session.handle_key(key_up(VK_SPACE));
        assert!(session.in_game_chat());

        // Press Enter with empty preedit: passes through to send message and returns to GamePassThrough.
        let send = session.handle_key(key_down(VK_RETURN));
        assert_eq!(
            send,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::GamePassThrough,
            }
        );
        assert!(!session.in_game_chat());
        let _ = session.handle_key(key_up(VK_RETURN));

        // WASD immediately passes through again.
        let w = session.handle_key(key_down(b'W' as u16));
        assert_eq!(
            w,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::GamePassThrough,
            }
        );
    }

    #[test]
    fn cs2_esc_and_enter_with_preedit_and_cancel_chat() {
        let reg = test_game_registry();
        let cs2 = reg.find_by_exe("cs2.exe").expect("cs2 profile");
        let lex = Arc::new(Lexicon::starter());
        let mut session = InputSession::new(lex, InputMode::Chinese);
        session.set_game_profile(Some(cs2));

        // Open team chat with 'U' (0x55).
        let open_u = session.handle_key(key_down(b'U' as u16));
        assert_eq!(
            open_u,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        assert!(session.in_game_chat());

        // Type raw preedit and press Esc: first Esc clears composition and stays in chat.
        type_ascii(&mut session, "ni");
        let esc1 = session.handle_key(key_down(VK_ESCAPE));
        assert_eq!(
            esc1,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        assert!(session.in_game_chat());

        // Second Esc with empty preedit passes through and exits chat -> GamePassThrough.
        let esc2 = session.handle_key(key_down(VK_ESCAPE));
        assert_eq!(
            esc2,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::GamePassThrough,
            }
        );
        assert!(!session.in_game_chat());

        // Re-open with 'Y', type raw ASCII "gg", press Enter -> commits raw preedit and stays in chat.
        let _ = session.handle_key(key_down(b'Y' as u16));
        type_ascii(&mut session, "gg");
        let enter1 = session.handle_key(key_down(VK_RETURN));
        assert_eq!(
            enter1,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("gg".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        assert!(session.in_game_chat());

        // Next Enter with empty preedit sends chat and returns to GamePassThrough.
        let enter2 = session.handle_key(key_down(VK_RETURN));
        assert_eq!(
            enter2,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::GamePassThrough,
            }
        );
        assert!(!session.in_game_chat());
    }

    #[test]
    fn cs2_console_tilde_locks_english_and_closes_via_tilde_or_esc() {
        let reg = test_game_registry();
        let cs2 = reg.find_by_exe("cs2.exe").expect("cs2 profile");
        let lex = Arc::new(Lexicon::starter());
        let mut session = InputSession::new(lex, InputMode::Chinese);
        session.set_game_profile(Some(cs2));

        // Open console with '~' (VK_OEM_3 = 0xC0).
        let open_con = session.handle_key(key_down(VK_OEM_3));
        assert_eq!(
            open_con,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::GamePassThrough,
            }
        );
        assert!(session.in_game_console());
        assert!(!session.in_game_chat());

        // Pressing 'Y' while console is open must NOT switch to Chinese.
        let y_in_con = session.handle_key(key_down(b'Y' as u16));
        assert_eq!(
            y_in_con,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::GamePassThrough,
            }
        );
        assert!(!session.in_game_chat());
        assert!(session.in_game_console());

        // Closing console with '~' re-enables 'Y' chat open.
        let close_con = session.handle_key(key_down(VK_OEM_3));
        assert_eq!(
            close_con,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::GamePassThrough,
            }
        );
        assert!(!session.in_game_console());

        // Open console again, then close with Esc.
        let _ = session.handle_key(key_down(VK_OEM_3));
        assert!(session.in_game_console());
        let esc_con = session.handle_key(key_down(VK_ESCAPE));
        assert_eq!(
            esc_con,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::GamePassThrough,
            }
        );
        assert!(!session.in_game_console());

        // Now 'Y' opens chat normally.
        let open_chat = session.handle_key(key_down(b'Y' as u16));
        assert_eq!(
            open_chat,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        assert!(session.in_game_chat());
    }

    #[test]
    fn lol_and_dnf_enter_opens_chat_types_chinese_and_enter_returns_to_passthrough() {
        let reg = test_game_registry();
        for exe in ["league of legends.exe", "dnf.exe"] {
            let prof = reg.find_by_exe(exe).expect("game profile");
            let lex = Arc::new(Lexicon::starter());
            let mut session = InputSession::new(lex, InputMode::Chinese);
            session.set_game_profile(Some(prof));

            // Ability keys pass through in GamePassThrough.
            for vk in [b'Q' as u16, b'W' as u16, b'E' as u16, b'R' as u16] {
                assert_eq!(
                    session.handle_key(key_down(vk)),
                    IpcResponse::StateUpdate {
                        consume: false,
                        commit_text: None,
                        composition: None,
                        mode: InputMode::GamePassThrough,
                    }
                );
            }

            // Enter opens chat (passes through + switches to Chinese).
            let open = session.handle_key(key_down(VK_RETURN));
            assert_eq!(
                open,
                IpcResponse::StateUpdate {
                    consume: false,
                    commit_text: None,
                    composition: None,
                    mode: InputMode::Chinese,
                }
            );
            assert!(session.in_game_chat());
            let _ = session.handle_key(key_up(VK_RETURN));

            // Type Chinese word and commit with Space.
            type_ascii(&mut session, "nihao");
            let commit = session.handle_key(key_down(VK_SPACE));
            assert_eq!(
                commit,
                IpcResponse::StateUpdate {
                    consume: true,
                    commit_text: Some("你好".to_owned()),
                    composition: None,
                    mode: InputMode::Chinese,
                }
            );
            assert!(session.in_game_chat());

            // Enter sends chat and returns to GamePassThrough.
            let send = session.handle_key(key_down(VK_RETURN));
            assert_eq!(
                send,
                IpcResponse::StateUpdate {
                    consume: false,
                    commit_text: None,
                    composition: None,
                    mode: InputMode::GamePassThrough,
                }
            );
            assert!(!session.in_game_chat());
            let _ = session.handle_key(key_up(VK_RETURN));
            assert_eq!(session.mode(), InputMode::GamePassThrough);
        }
    }

    #[test]
    fn right_alt_and_ctrl_space_toggle_language_within_game_chat() {
        let reg = test_game_registry();
        let cs2 = reg.find_by_exe("cs2.exe").expect("cs2 profile");
        let lex = Arc::new(Lexicon::starter());
        let mut session = InputSession::new(lex, InputMode::Chinese);
        session.set_game_profile(Some(cs2));

        // Open chat with Y.
        let _ = session.handle_key(key_down(b'Y' as u16));
        assert!(session.in_game_chat());
        assert_eq!(session.mode(), InputMode::Chinese);

        // Right Alt via VK_RMENU (0xA5) switches Chinese -> English while staying in chat.
        let ralt1 = session.handle_key(KeyEvent {
            virtual_key: VK_RMENU,
            scan_code: SCAN_RALT,
            modifiers: modifiers::ALT,
            is_key_up: false,
        });
        assert_eq!(
            ralt1,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: None,
                composition: None,
                mode: InputMode::English,
            }
        );
        assert!(session.in_game_chat());
        let _ = session.handle_key(KeyEvent {
            virtual_key: VK_RMENU,
            scan_code: SCAN_RALT,
            modifiers: 0,
            is_key_up: true,
        });

        // Typing 'a' in English chat passes through directly.
        assert_eq!(
            session.handle_key(key_down(b'A' as u16)),
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::English,
            }
        );

        // Right Alt via VK_MENU (0x12) + extended scan_code 0x138 switches English -> Chinese.
        let ralt2 = session.handle_key(KeyEvent {
            virtual_key: VK_MENU,
            scan_code: SCAN_RALT,
            modifiers: modifiers::ALT,
            is_key_up: false,
        });
        assert_eq!(
            ralt2,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        assert!(session.in_game_chat());
        let _ = session.handle_key(KeyEvent {
            virtual_key: VK_MENU,
            scan_code: SCAN_RALT,
            modifiers: 0,
            is_key_up: true,
        });

        // Left Alt (VK_MENU + scan_code 0x38) must NOT toggle language.
        let lalt = session.handle_key(KeyEvent {
            virtual_key: VK_MENU,
            scan_code: 0x38,
            modifiers: modifiers::ALT,
            is_key_up: false,
        });
        assert_eq!(
            lalt,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // Ctrl+Space switches Chinese -> English and back while staying in chat.
        let cs1 = session.handle_key(key_down_mod(VK_SPACE, modifiers::CTRL));
        assert_eq!(
            cs1,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: None,
                composition: None,
                mode: InputMode::English,
            }
        );
        assert!(session.in_game_chat());

        // Enter while in English chat still exits chat and returns to GamePassThrough.
        let send_en = session.handle_key(key_down(VK_RETURN));
        assert_eq!(
            send_en,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::GamePassThrough,
            }
        );
        assert!(!session.in_game_chat());

        // Re-open chat and verify Ctrl+Space toggles back from English -> Chinese as well.
        let _ = session.handle_key(key_down(b'Y' as u16));
        let _ = session.handle_key(key_down_mod(VK_SPACE, modifiers::CTRL));
        assert_eq!(session.mode(), InputMode::English);
        let cs2_back = session.handle_key(key_down_mod(VK_SPACE, modifiers::CTRL));
        assert_eq!(
            cs2_back,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        assert!(session.in_game_chat());
    }

    #[test]
    fn focus_lost_and_reset_restore_game_passthrough_and_preserve_desktop_regression() {
        let reg = test_game_registry();
        let cs2 = reg.find_by_exe("cs2.exe").expect("cs2 profile");
        let lex = Arc::new(Lexicon::starter());

        // Game session: FocusChanged(false) and Reset exit chat/console and return to GamePassThrough.
        let mut game_session = InputSession::new(lex.clone(), InputMode::Chinese);
        game_session.set_game_profile(Some(cs2));
        let _ = game_session.handle_key(key_down(b'Y' as u16));
        assert!(game_session.in_game_chat());
        assert_eq!(game_session.mode(), InputMode::Chinese);

        game_session.handle_focus_changed(false, false);
        assert!(!game_session.in_game_chat());
        assert!(!game_session.in_game_console());
        assert_eq!(game_session.mode(), InputMode::GamePassThrough);

        let _ = game_session.handle_key(key_down(VK_OEM_3));
        assert!(game_session.in_game_console());
        game_session.reset();
        assert!(!game_session.in_game_console());
        assert!(!game_session.in_game_chat());
        assert_eq!(game_session.mode(), InputMode::GamePassThrough);

        // Non-game desktop session regression: Left Shift tap, typing, Enter, Esc, Reset unchanged.
        let mut desktop = InputSession::new(lex, InputMode::Chinese);
        assert!(!desktop.is_game_shield_active());
        assert!(!desktop.in_game_chat());

        // Left Shift tap toggles Chinese -> English -> Chinese in desktop apps.
        let _ = desktop.handle_key(KeyEvent {
            virtual_key: VK_LSHIFT,
            scan_code: 0x2A,
            modifiers: modifiers::SHIFT,
            is_key_up: false,
        });
        let up1 = desktop.handle_key(KeyEvent {
            virtual_key: VK_LSHIFT,
            scan_code: 0x2A,
            modifiers: 0,
            is_key_up: true,
        });
        assert_eq!(
            up1,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::English,
            }
        );

        let _ = desktop.handle_key(KeyEvent {
            virtual_key: VK_SHIFT,
            scan_code: 0x2A,
            modifiers: modifiers::SHIFT,
            is_key_up: false,
        });
        let up2 = desktop.handle_key(KeyEvent {
            virtual_key: VK_SHIFT,
            scan_code: 0x2A,
            modifiers: 0,
            is_key_up: true,
        });
        assert_eq!(
            up2,
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // Normal Chinese typing + Enter/Esc passthrough without switching to GamePassThrough.
        type_ascii(&mut desktop, "nihao");
        assert_eq!(
            desktop.handle_key(key_down(VK_SPACE)),
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("你好".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        assert_eq!(
            desktop.handle_key(key_down(VK_RETURN)),
            IpcResponse::StateUpdate {
                consume: false,
                commit_text: None,
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        desktop.reset();
        assert_eq!(desktop.mode(), InputMode::Chinese);
    }

    #[test]
    fn slash_symbols_special_fonts_and_ctrl_dot_punctuation_toggle() {
        let lex = Arc::new(Lexicon::starter());
        let mut session = InputSession::new(lex, InputMode::Chinese);

        // Unshifted '/' starts symbol palette and Space commits literal '/'.
        let slash_ev = key_down(VK_OEM_2);
        assert!(session.would_consume_key(slash_ev));
        let _ = session.handle_key(slash_ev);
        assert_eq!(
            session.handle_key(key_down(VK_SPACE)),
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("/".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // `/bd` lists Chinese punctuation and '1' commits '，'.
        let _ = session.handle_key(key_down(VK_OEM_2));
        for ch in *b"BD" {
            let ev = key_down(ch as u16);
            assert!(session.would_consume_key(ev));
            let _ = session.handle_key(ev);
        }
        assert_eq!(
            session.handle_key(key_down(0x31)),
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("，".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // `/fdaimon` lists Gothic Daimon #1.
        let _ = session.handle_key(key_down(VK_OEM_2));
        let _ = session.handle_key(key_down(b'F' as u16));
        let _ = session.handle_key(key_down_mod(b'D' as u16, modifiers::SHIFT));
        for ch in *b"AIMON" {
            let ev = key_down(ch as u16);
            assert!(session.would_consume_key(ev));
            let _ = session.handle_key(ev);
        }
        assert_eq!(
            session.handle_key(key_down(0x31)),
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("𝕯𝖆𝖎𝖒𝖔𝖓".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // Ctrl+. toggles Chinese punctuation off -> comma/period pass through.
        let ctrl_dot = key_down_mod(VK_OEM_PERIOD, modifiers::CTRL);
        assert!(session.would_consume_key(ctrl_dot));
        assert!(session.chinese_punctuation());
        let resp = session.handle_key(ctrl_dot);
        match resp {
            IpcResponse::StateUpdate { consume, .. } => assert!(consume),
            _ => panic!("expected StateUpdate"),
        }
        assert!(!session.chinese_punctuation());
        assert!(!session.would_consume_key(key_down(VK_OEM_COMMA)));
        let _ = session.handle_key(ctrl_dot);
        assert!(session.chinese_punctuation());
        assert!(session.would_consume_key(key_down(VK_OEM_COMMA)));
    }

    #[test]
    fn single_letter_syllable_multipage_and_page_size_nine_selection() {
        let lex = Arc::new(Lexicon::starter());
        let mut session = InputSession::new(lex, InputMode::Chinese);
        session.set_page_size(9);

        for sample in ["y", "zh", "shi"] {
            let _ = session.handle_key(key_down(VK_ESCAPE));
            type_ascii(&mut session, sample);
            let comp = session.composition().expect("sample composition");
            assert!(
                comp.total_candidates > 9,
                "expected multi-page candidates for {sample}, got {}",
                comp.total_candidates
            );
            assert_eq!(comp.page_size, 9);
            assert_eq!(comp.candidates.len(), 9);

            // '.' pages forward and ',' pages back cleanly.
            let next_resp = session.handle_key(key_down(VK_OEM_PERIOD));
            let next_page = match next_resp {
                IpcResponse::StateUpdate {
                    composition: Some(c),
                    ..
                } => c,
                other => panic!("expected page 1 for {sample}, got {other:?}"),
            };
            assert_eq!(next_page.page_index, 1);

            let prev_resp = session.handle_key(key_down(VK_OEM_COMMA));
            let prev_page = match prev_resp {
                IpcResponse::StateUpdate {
                    composition: Some(c),
                    ..
                } => c,
                other => panic!("expected page 0 for {sample}, got {other:?}"),
            };
            assert_eq!(prev_page.page_index, 0);
        }

        // Verify keys '8' and '9' commit candidates 8 and 9 when page_size == 9.
        let _ = session.handle_key(key_down(VK_ESCAPE));
        type_ascii(&mut session, "shi");
        let comp = session.composition().expect("shi composition");
        let expected_8 = comp.candidates[7].text.clone();
        assert_eq!(
            session.handle_key(key_down(0x38)),
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some(expected_8),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
        type_ascii(&mut session, "shi");
        let expected_9 = session.composition().expect("shi composition 2").candidates[8]
            .text
            .clone();
        assert_eq!(
            session.handle_key(key_down(0x39)),
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some(expected_9),
                composition: None,
                mode: InputMode::Chinese,
            }
        );
    }

    #[test]
    fn auto_cn_en_space_inserts_space_only_when_enabled() {
        let lex = Arc::new(Lexicon::new());
        let mut s_off = InputSession::new(Arc::clone(&lex), InputMode::Chinese);
        type_ascii(&mut s_off, "nihao");
        let r1 = s_off.handle_key(key_down(VK_SPACE));
        assert!(matches!(r1, IpcResponse::StateUpdate { commit_text: Some(ref t), .. } if t == "你好"));
        type_ascii(&mut s_off, "ok");
        let r2 = s_off.handle_key(key_down(VK_RETURN));
        assert!(matches!(r2, IpcResponse::StateUpdate { commit_text: Some(ref t), .. } if t == "ok"));

        let mut s_on = InputSession::new(lex, InputMode::Chinese);
        s_on.set_auto_cn_en_space(true);
        type_ascii(&mut s_on, "nihao");
        let c1 = s_on.handle_key(key_down(VK_SPACE));
        assert!(matches!(c1, IpcResponse::StateUpdate { commit_text: Some(ref t), .. } if t == "你好"));
        type_ascii(&mut s_on, "ok");
        let c2 = s_on.handle_key(key_down(VK_RETURN));
        assert!(matches!(c2, IpcResponse::StateUpdate { commit_text: Some(ref t), .. } if t == " ok"));
        type_ascii(&mut s_on, "nihao");
        let c3 = s_on.handle_key(key_down(VK_SPACE));
        assert!(matches!(c3, IpcResponse::StateUpdate { commit_text: Some(ref t), .. } if t == " 你好"));
    }

    #[test]
    fn inline_calculator_and_rq_datetime_work_end_to_end() {
        let lex = Arc::new(Lexicon::new());
        let mut s = InputSession::new(lex, InputMode::Chinese);

        // `=1+2*3` + Space -> "7"
        assert!(s.would_consume_key(key_down(VK_OEM_PLUS)));
        let _ = s.handle_key(key_down(VK_OEM_PLUS));
        let _ = s.handle_key(key_down(b'1' as u16));
        let _ = s.handle_key(key_down_mod(VK_OEM_PLUS, modifiers::SHIFT));
        let _ = s.handle_key(key_down(b'2' as u16));
        let _ = s.handle_key(key_down_mod(b'8' as u16, modifiers::SHIFT));
        let _ = s.handle_key(key_down(b'3' as u16));
        assert!(s.would_consume_key(key_down(VK_SPACE)));
        let out = s.handle_key(key_down(VK_SPACE));
        assert_eq!(
            out,
            IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("7".to_owned()),
                composition: None,
                mode: InputMode::Chinese,
            }
        );

        // `rq` includes a YYYY-MM-DD candidate alongside Chinese matches.
        type_ascii(&mut s, "rq");
        let comp = s.composition().expect("rq composition");
        assert!(
            comp.candidates
                .iter()
                .any(|c| c.comment.as_deref() == Some("日期") && c.text.contains('-')),
            "expected date snippet in {:?}",
            comp.candidates
        );
    }

    #[test]
    fn tsf_observe_test_key_shift_toggle_and_guards() {
        let tsf_dispatch = |s: &mut InputSession, ev: KeyEvent| -> (bool, Option<IpcResponse>) {
            if s.observe_test_key(ev) {
                (true, Some(s.handle_key(ev)))
            } else {
                (false, None)
            }
        };

        let lex = Arc::new(Lexicon::starter());
        let mut s = InputSession::new(Arc::clone(&lex), InputMode::Chinese);

        // 1. Idle Chinese -> Shift tap -> English -> Shift tap -> Chinese.
        let (c1, _) = tsf_dispatch(&mut s, key_down(VK_SHIFT));
        assert!(!c1);
        let (c2, _) = tsf_dispatch(&mut s, key_up(VK_SHIFT));
        assert!(!c2);
        assert_eq!(s.mode(), InputMode::English);

        // Duplicate Shift-up TestKey must be idempotent.
        let (c_dup, _) = tsf_dispatch(&mut s, key_up(VK_SHIFT));
        assert!(!c_dup);
        assert_eq!(s.mode(), InputMode::English);

        // 2. Shift+A in English does NOT toggle back to Chinese.
        let _ = tsf_dispatch(&mut s, key_down(VK_SHIFT));
        let _ = tsf_dispatch(&mut s, key_down_mod(b'A' as u16, modifiers::SHIFT));
        let _ = tsf_dispatch(&mut s, key_up(VK_SHIFT));
        assert_eq!(s.mode(), InputMode::English);

        // Second clean Shift tap returns to Chinese.
        let _ = tsf_dispatch(&mut s, key_down(VK_SHIFT));
        let _ = tsf_dispatch(&mut s, key_up(VK_SHIFT));
        assert_eq!(s.mode(), InputMode::Chinese);

        // 3. Shift+A in Chinese does NOT toggle to English.
        let _ = tsf_dispatch(&mut s, key_down(VK_SHIFT));
        let _ = tsf_dispatch(&mut s, key_down_mod(b'A' as u16, modifiers::SHIFT));
        let _ = tsf_dispatch(&mut s, key_up(VK_SHIFT));
        assert_eq!(s.mode(), InputMode::Chinese);

        // 4. Duplicate observe_test_key('n') x3 + single handle_key('n') yields "n".
        assert!(s.observe_test_key(key_down(b'N' as u16)));
        assert!(s.observe_test_key(key_down(b'N' as u16)));
        assert!(s.observe_test_key(key_down(b'N' as u16)));
        let _ = s.handle_key(key_down(b'N' as u16));
        assert_eq!(s.composition().unwrap().preedit, "n");
        let _ = tsf_dispatch(&mut s, key_down(VK_ESCAPE));

        // 5. Composing "nihao" + Shift tap commits raw "nihao" and switches to English.
        for ch in ['N', 'I', 'H', 'A', 'O'] {
            let (c, _) = tsf_dispatch(&mut s, key_down(ch as u16));
            assert!(c);
        }
        let (down_c, _) = tsf_dispatch(&mut s, key_down(VK_SHIFT));
        assert!(!down_c);
        let (up_c, up_resp) = tsf_dispatch(&mut s, key_up(VK_SHIFT));
        assert!(up_c);
        assert_eq!(
            up_resp,
            Some(IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some("nihao".to_owned()),
                composition: None,
                mode: InputMode::English,
            })
        );

        // 6. GamePassThrough never toggles mode on Shift tap.
        s.set_mode(InputMode::GamePassThrough);
        let _ = tsf_dispatch(&mut s, key_down(VK_SHIFT));
        let _ = tsf_dispatch(&mut s, key_up(VK_SHIFT));
        assert_eq!(s.mode(), InputMode::GamePassThrough);

        // 7. Game profile with block_left_shift_toggle blocks Left Shift tap.
        s.set_mode(InputMode::Chinese);
        s.set_game_profile(Some(GameProfile {
            exe_name: "test.exe".to_owned(),
            block_left_shift_toggle: true,
            chat_open_vks: vec![],
            console_vks: vec![],
            strict_anticheat_fallback: false,
            auto_return_to_english_on_send: true,
        }));
        s.in_game_chat = true;
        s.mode = InputMode::Chinese;
        let left_shift_down = KeyEvent {
            virtual_key: VK_SHIFT,
            scan_code: 0x2A,
            modifiers: modifiers::SHIFT,
            is_key_up: false,
        };
        let left_shift_up = KeyEvent {
            virtual_key: VK_SHIFT,
            scan_code: 0x2A,
            modifiers: 0,
            is_key_up: true,
        };
        let _ = tsf_dispatch(&mut s, left_shift_down);
        let _ = tsf_dispatch(&mut s, left_shift_up);
        assert_eq!(s.mode(), InputMode::Chinese);
    }

    #[test]
    fn shift_long_hold_does_not_toggle() {
        let lex = Arc::new(Lexicon::starter());
        let mut s = InputSession::new(lex, InputMode::Chinese);

        // Long Shift hold (>550ms, e.g. Shift+Click selection) must NOT toggle mode.
        assert!(!s.observe_test_key(key_down(VK_SHIFT)));
        s.shift_down_at = Some(std::time::Instant::now() - std::time::Duration::from_millis(620));
        assert!(!s.observe_test_key(key_up(VK_SHIFT)));
        assert_eq!(s.mode(), InputMode::Chinese);

        // Normal crisp Shift tap still toggles cleanly.
        assert!(!s.observe_test_key(key_down(VK_SHIFT)));
        assert!(!s.observe_test_key(key_up(VK_SHIFT)));
        assert_eq!(s.mode(), InputMode::English);
    }
}
