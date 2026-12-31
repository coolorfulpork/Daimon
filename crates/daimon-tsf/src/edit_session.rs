use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use daimon_ipc::protocol::CaretRect;
use windows::Win32::Foundation::{BOOL, E_FAIL, RECT};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::TextServices::{
    ITfCompartmentMgr, ITfComposition, ITfCompositionSink, ITfContext, ITfContextComposition,
    ITfEditSession, ITfEditSession_Impl, ITfInputScope, ITfInsertAtSelection, ITfRange,
    InputScope, GUID_COMPARTMENT_KEYBOARD_DISABLED, GUID_PROP_INPUTSCOPE,
    INSERT_TEXT_AT_SELECTION_FLAGS, IS_PASSWORD, IS_PRIVATE, TF_AE_NONE, TF_ANCHOR_END,
    TF_ANCHOR_START, TF_DEFAULT_SELECTION, TF_IAS_QUERYONLY, TF_SELECTION, TF_SELECTIONSTYLE,
};
use windows_core::{implement, Error, Interface, IUnknown, Result};

pub enum EditSessionOp {
    ApplyState {
        preedit: Option<String>,
        caret_pos: Option<u16>,
        commit_text: Option<String>,
        caret_out: Arc<Mutex<Option<CaretRect>>>,
    },
    InspectFocus {
        is_password_out: Arc<Mutex<bool>>,
        keyboard_disabled_out: Arc<Mutex<bool>>,
        caret_out: Arc<Mutex<Option<CaretRect>>>,
    },
    EndComposition,
}

#[implement(ITfEditSession)]
pub struct DaimonEditSession {
    context: ITfContext,
    sink: Option<ITfCompositionSink>,
    composition: Arc<Mutex<Option<ITfComposition>>>,
    op: EditSessionOp,
}

impl DaimonEditSession {
    pub fn new(
        context: ITfContext,
        sink: Option<ITfCompositionSink>,
        composition: Arc<Mutex<Option<ITfComposition>>>,
        op: EditSessionOp,
    ) -> Self {
        Self {
            context,
            sink,
            composition,
            op,
        }
    }

    fn apply_state(
        &self,
        ec: u32,
        preedit: &Option<String>,
        caret_pos: Option<u16>,
        commit_text: &Option<String>,
        caret_out: &Arc<Mutex<Option<CaretRect>>>,
    ) -> Result<()> {
        if let Some(commit) = commit_text.as_deref() {
            let utf16: Vec<u16> = commit.encode_utf16().collect();
            let active_comp = self.take_composition();
            if let Some(comp) = active_comp {
                let range = unsafe { comp.GetRange()? };
                unsafe { range.SetText(ec, 0, &utf16)? };
                self.collapse_and_select_at(ec, &range, caret_pos, utf16.len())?;
                let _ = unsafe { comp.EndComposition(ec) };
            } else {
                let insert: ITfInsertAtSelection = self.context.cast()?;
                let range = unsafe {
                    insert.InsertTextAtSelection(ec, INSERT_TEXT_AT_SELECTION_FLAGS(0), &utf16)?
                };
                self.collapse_and_select_at(ec, &range, caret_pos, utf16.len())?;
            }
        }

        match preedit.as_deref() {
            Some(text) if !text.is_empty() => {
                let utf16: Vec<u16> = text.encode_utf16().collect();
                let range = if let Some(comp) = self.clone_composition() {
                    let r = unsafe { comp.GetRange()? };
                    unsafe { r.SetText(ec, 0, &utf16)? };
                    r
                } else {
                    let insert: ITfInsertAtSelection = self.context.cast()?;
                    let target_range =
                        unsafe { insert.InsertTextAtSelection(ec, TF_IAS_QUERYONLY, &[])? };
                    let ctx_comp: ITfContextComposition = self.context.cast()?;
                    let sink = self.sink.as_ref().ok_or_else(|| Error::from(E_FAIL))?;
                    let comp = unsafe { ctx_comp.StartComposition(ec, &target_range, sink)? };
                    let r = unsafe { comp.GetRange()? };
                    unsafe { r.SetText(ec, 0, &utf16)? };
                    self.set_composition(Some(comp));
                    r
                };

                self.collapse_and_select_at(ec, &range, caret_pos, utf16.len())?;
                if let Some(rect) = self.query_text_ext(ec, &range) {
                    if let Ok(mut out) = caret_out.lock() {
                        *out = Some(rect);
                    }
                }
            }
            _ => {
                if let Some(comp) = self.take_composition() {
                    if let Ok(range) = unsafe { comp.GetRange() } {
                        let _ = unsafe { range.SetText(ec, 0, &[]) };
                        let _ = self.collapse_and_select(ec, &range);
                    }
                    let _ = unsafe { comp.EndComposition(ec) };
                }
                if let Some(rect) = self.query_selection_caret(ec) {
                    if let Ok(mut out) = caret_out.lock() {
                        *out = Some(rect);
                    }
                }
            }
        }

        Ok(())
    }

    fn inspect_focus(
        &self,
        ec: u32,
        is_password_out: &Arc<Mutex<bool>>,
        keyboard_disabled_out: &Arc<Mutex<bool>>,
        caret_out: &Arc<Mutex<Option<CaretRect>>>,
    ) -> Result<()> {
        let kb_disabled = check_compartment_bool(&self.context, &GUID_COMPARTMENT_KEYBOARD_DISABLED);
        if let Ok(mut out) = keyboard_disabled_out.lock() {
            *out = kb_disabled;
        }

        let is_password = check_password_input_scope(&self.context, ec);
        if let Ok(mut out) = is_password_out.lock() {
            *out = is_password;
        }

        if let Some(rect) = self.query_selection_caret(ec) {
            if let Ok(mut out) = caret_out.lock() {
                *out = Some(rect);
            }
        }

        Ok(())
    }

    fn end_composition(&self, ec: u32) -> Result<()> {
        if let Some(comp) = self.take_composition() {
            let _ = unsafe { comp.EndComposition(ec) };
        }
        Ok(())
    }

    fn collapse_and_select_at(
        &self,
        ec: u32,
        range: &ITfRange,
        caret_pos: Option<u16>,
        utf16_len: usize,
    ) -> Result<()> {
        let caret_range = unsafe { range.Clone()? };
        match caret_pos {
            Some(pos) if (pos as usize) < utf16_len => {
                unsafe { caret_range.Collapse(ec, TF_ANCHOR_START)? };
                let mut shifted = 0i32;
                let _ = unsafe { caret_range.ShiftStart(ec, pos as i32, &mut shifted, std::ptr::null()) };
                let _ = unsafe { caret_range.Collapse(ec, TF_ANCHOR_START) };
            }
            _ => {
                unsafe { caret_range.Collapse(ec, TF_ANCHOR_END)? };
            }
        }
        let mut selections = [TF_SELECTION {
            range: std::mem::ManuallyDrop::new(Some(caret_range)),
            style: TF_SELECTIONSTYLE {
                ase: TF_AE_NONE,
                fInterimChar: BOOL(0),
            },
        }];
        let res = unsafe { self.context.SetSelection(ec, &selections) };
        unsafe {
            std::mem::ManuallyDrop::drop(&mut selections[0].range);
        }
        res
    }

    fn collapse_and_select(&self, ec: u32, range: &ITfRange) -> Result<()> {
        self.collapse_and_select_at(ec, range, None, 0)
    }

    fn query_selection_caret(&self, ec: u32) -> Option<CaretRect> {
        let mut selections = [TF_SELECTION::default()];
        let mut fetched = 0u32;
        if unsafe {
            self.context
                .GetSelection(ec, TF_DEFAULT_SELECTION, &mut selections, &mut fetched)
        }
        .is_err()
            || fetched == 0
        {
            return None;
        }

        let rect = selections[0]
            .range
            .as_ref()
            .and_then(|r| self.query_text_ext(ec, r));
        unsafe {
            std::mem::ManuallyDrop::drop(&mut selections[0].range);
        }
        rect
    }

    fn query_text_ext(&self, ec: u32, range: &ITfRange) -> Option<CaretRect> {
        let view = unsafe { self.context.GetActiveView().ok()? };
        let mut rc = RECT::default();
        let mut clipped = BOOL(0);
        unsafe { view.GetTextExt(ec, range, &mut rc, &mut clipped).ok()? };
        Some(CaretRect {
            left: rc.left,
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
        })
    }

    fn clone_composition(&self) -> Option<ITfComposition> {
        self.composition.lock().ok()?.clone()
    }

    fn take_composition(&self) -> Option<ITfComposition> {
        self.composition.lock().ok()?.take()
    }

    fn set_composition(&self, comp: Option<ITfComposition>) {
        if let Ok(mut guard) = self.composition.lock() {
            *guard = comp;
        }
    }
}

impl ITfEditSession_Impl for DaimonEditSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        match &self.op {
            EditSessionOp::ApplyState {
                preedit,
                caret_pos,
                commit_text,
                caret_out,
            } => self.apply_state(ec, preedit, *caret_pos, commit_text, caret_out),
            EditSessionOp::InspectFocus {
                is_password_out,
                keyboard_disabled_out,
                caret_out,
            } => self.inspect_focus(ec, is_password_out, keyboard_disabled_out, caret_out),
            EditSessionOp::EndComposition => self.end_composition(ec),
        }
    }
}

fn check_compartment_bool(context: &ITfContext, guid: &windows_core::GUID) -> bool {
    let Ok(mgr) = context.cast::<ITfCompartmentMgr>() else {
        return false;
    };
    let Ok(comp) = (unsafe { mgr.GetCompartment(guid) }) else {
        return false;
    };
    let Ok(val) = (unsafe { comp.GetValue() }) else {
        return false;
    };
    i32::try_from(&val).map(|v| v != 0).unwrap_or(false)
}

fn check_password_input_scope(context: &ITfContext, ec: u32) -> bool {
    let Ok(prop) = (unsafe { context.GetProperty(&GUID_PROP_INPUTSCOPE) }) else {
        return false;
    };

    let mut selections = [TF_SELECTION::default()];
    let mut fetched = 0u32;
    if unsafe {
        context.GetSelection(ec, TF_DEFAULT_SELECTION, &mut selections, &mut fetched)
    }
    .is_err()
        || fetched == 0
    {
        return false;
    }

    let is_sensitive = selections[0]
        .range
        .as_ref()
        .map(|range| {
            let Ok(variant) = (unsafe { prop.GetValue(ec, range) }) else {
                return false;
            };
            let Ok(unknown) = IUnknown::try_from(&variant) else {
                return false;
            };
            let Ok(input_scope) = unknown.cast::<ITfInputScope>() else {
                return false;
            };
            let mut scopes: *mut InputScope = std::ptr::null_mut();
            let mut count = 0u32;
            if unsafe { input_scope.GetInputScopes(&mut scopes, &mut count) }.is_err() {
                return false;
            }
            if scopes.is_null() {
                return false;
            }
            let sensitive = unsafe {
                let slice = std::slice::from_raw_parts(scopes, count as usize);
                slice.iter().any(|s| *s == IS_PASSWORD || *s == IS_PRIVATE)
            };
            unsafe {
                CoTaskMemFree(Some(scopes as *const c_void));
            }
            sensitive
        })
        .unwrap_or(false);

    unsafe {
        std::mem::ManuallyDrop::drop(&mut selections[0].range);
    }
    is_sensitive
}
