use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use daimon_ipc::protocol::{
    modifiers, CaretRect, CompositionState, IpcRequest, IpcResponse, KeyAction, KeyEvent,
};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, FALSE, LPARAM, S_OK, TRUE, WPARAM,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CAPITAL, VK_CONTROL, VK_LSHIFT, VK_MENU, VK_RMENU, VK_RSHIFT, VK_SHIFT,
};
use windows::Win32::UI::TextServices::{
    ITfCandidateListUIElement, ITfComposition, ITfCompositionSink, ITfCompositionSink_Impl,
    ITfContext, ITfDocumentMgr, ITfEditSession, ITfKeyEventSink, ITfKeyEventSink_Impl,
    ITfKeystrokeMgr, ITfSource, ITfTextInputProcessorEx, ITfTextInputProcessorEx_Impl,
    ITfTextInputProcessor_Impl, ITfThreadMgr, ITfThreadMgrEventSink, ITfThreadMgrEventSink_Impl,
    ITfUIElement, ITfUIElementMgr, TF_ES_ASYNCDONTCARE, TF_ES_READ, TF_ES_READWRITE, TF_ES_SYNC,
    TF_INVALID_COOKIE, TF_TMAE_UIELEMENTENABLEDONLY,
};
use windows_core::{implement, Error, GUID, Interface, IUnknown, IUnknownImpl, Result};

use crate::edit_session::{DaimonEditSession, EditSessionOp};
use crate::pipe::PipeClient;
use crate::uiless::{CandidateUiData, DaimonCandidateUiElement};
use crate::{dec_ref, inc_ref};

#[implement(IClassFactory)]
pub struct DaimonClassFactory;

impl DaimonClassFactory {
    pub fn new() -> Self {
        inc_ref();
        Self
    }
}

impl Drop for DaimonClassFactory {
    fn drop(&mut self) {
        dec_ref();
    }
}

impl IClassFactory_Impl for DaimonClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> Result<()> {
        let res = catch_unwind(AssertUnwindSafe(|| {
            if ppvobject.is_null() || riid.is_null() {
                return Err(Error::from(E_INVALIDARG));
            }
            unsafe {
                *ppvobject = std::ptr::null_mut();
            }
            if punkouter.is_some() {
                return Err(Error::from(CLASS_E_NOAGGREGATION));
            }

            let service: IUnknown = DaimonTextService::new().into();
            let hr = unsafe { service.query(riid, ppvobject) };
            if hr == S_OK {
                Ok(())
            } else {
                Err(Error::from(hr))
            }
        }));
        res.unwrap_or_else(|_| Err(Error::from(E_FAIL)))
    }

    fn LockServer(&self, flock: BOOL) -> Result<()> {
        if flock.as_bool() {
            inc_ref();
        } else {
            dec_ref();
        }
        Ok(())
    }
}

const VK_TAB_CODE: u16 = 0x09;
const DUP_WINDOW_NO_KEYUP: Duration = Duration::from_millis(40);
const DUP_WINDOW_HARD: Duration = Duration::from_millis(16);

struct LastConsumedDown {
    vk: u16,
    scan_code: u16,
    at: Instant,
    saw_key_up: bool,
}

fn is_modifier_vk(vk: u16) -> bool {
    vk == VK_SHIFT.0
        || vk == VK_LSHIFT.0
        || vk == VK_RSHIFT.0
        || vk == VK_MENU.0
        || vk == VK_RMENU.0
        || vk == VK_CONTROL.0
}

fn needs_keyup_ipc(vk: u16) -> bool {
    vk == VK_SHIFT.0
        || vk == VK_LSHIFT.0
        || vk == VK_RSHIFT.0
        || vk == VK_MENU.0
        || vk == VK_RMENU.0
        || vk == VK_TAB_CODE
}

/// Detects duplicate non-repeat `OnKeyDown` deliveries emitted by Chromium/CEF
/// hosts (e.g. Steam Friends chat) or secondary-monitor focus transitions.
fn is_duplicate_keydown(
    prev: Option<(u16, u16, Duration, bool)>,
    vk: u16,
    scan: u16,
    is_os_repeat: bool,
) -> bool {
    if is_os_repeat || is_modifier_vk(vk) {
        return false;
    }
    let Some((p_vk, p_scan, elapsed, saw_key_up)) = prev else {
        return false;
    };
    if p_vk != vk || p_scan != scan {
        return false;
    }
    (!saw_key_up && elapsed < DUP_WINDOW_NO_KEYUP) || elapsed < DUP_WINDOW_HARD
}

struct ServiceState {
    thread_mgr: Option<ITfThreadMgr>,
    doc_mgr: Option<ITfDocumentMgr>,
    client_id: u32,
    thread_mgr_sink_cookie: u32,
    pipe: PipeClient,
    ui_element: Option<ITfUIElement>,
    ui_element_id: Option<u32>,
    host_renders_ui: bool,
    last_consumed_down: Option<LastConsumedDown>,
    is_password: bool,
    keyboard_disabled: bool,
}

impl ServiceState {
    fn new() -> Self {
        Self {
            thread_mgr: None,
            doc_mgr: None,
            client_id: TF_INVALID_COOKIE,
            thread_mgr_sink_cookie: TF_INVALID_COOKIE,
            pipe: PipeClient::new(false),
            ui_element: None,
            ui_element_id: None,
            host_renders_ui: false,
            last_consumed_down: None,
            is_password: false,
            keyboard_disabled: false,
        }
    }
}

#[implement(
    ITfTextInputProcessorEx,
    ITfKeyEventSink,
    ITfThreadMgrEventSink,
    ITfCompositionSink
)]
pub struct DaimonTextService {
    state: Mutex<ServiceState>,
    composition: Arc<Mutex<Option<ITfComposition>>>,
    candidate_data: Arc<Mutex<CandidateUiData>>,
}

impl DaimonTextService {
    pub fn new() -> Self {
        inc_ref();
        Self {
            state: Mutex::new(ServiceState::new()),
            composition: Arc::new(Mutex::new(None)),
            candidate_data: Arc::new(Mutex::new(CandidateUiData::default())),
        }
    }

    fn handle_focus_change(
        &self,
        comp_sink: Option<ITfCompositionSink>,
        pdimfocus: Option<&ITfDocumentMgr>,
    ) {
        let (thread_mgr, client_id) = match self.state.lock() {
            Ok(mut st) => {
                st.doc_mgr = pdimfocus.cloned();
                st.last_consumed_down = None;
                (st.thread_mgr.clone(), st.client_id)
            }
            Err(_) => return,
        };

        let Some(doc_mgr) = pdimfocus else {
            self.end_ui_element(thread_mgr.as_ref());
            if let Ok(mut st) = self.state.lock() {
                st.is_password = false;
                st.keyboard_disabled = false;
                let _ = st.pipe.request(&IpcRequest::FocusChanged {
                    has_focus: false,
                    is_password: false,
                });
            }
            return;
        };

        let mut is_password = false;
        let mut keyboard_disabled = false;
        let mut caret: Option<CaretRect> = None;

        if let Ok(context) = unsafe { doc_mgr.GetTop() } {
            let pw_out = Arc::new(Mutex::new(false));
            let kb_out = Arc::new(Mutex::new(false));
            let caret_out = Arc::new(Mutex::new(None));

            let session: ITfEditSession = DaimonEditSession::new(
                context.clone(),
                comp_sink,
                self.composition.clone(),
                EditSessionOp::InspectFocus {
                    is_password_out: pw_out.clone(),
                    keyboard_disabled_out: kb_out.clone(),
                    caret_out: caret_out.clone(),
                },
            )
            .into();

            if unsafe {
                context.RequestEditSession(client_id, &session, TF_ES_SYNC | TF_ES_READ)
            }
            .is_ok()
            {
                is_password = pw_out.lock().map(|g| *g).unwrap_or(false);
                keyboard_disabled = kb_out.lock().map(|g| *g).unwrap_or(false);
                caret = caret_out.lock().ok().and_then(|g| *g);
            }
        }

        if let Ok(mut st) = self.state.lock() {
            st.is_password = is_password;
            st.keyboard_disabled = keyboard_disabled;
            let _ = st.pipe.request(&IpcRequest::FocusChanged {
                has_focus: true,
                is_password,
            });
            if let Some(rect) = caret {
                let _ = st.pipe.request(&IpcRequest::UpdateCaret(rect));
            }
        }
    }

    fn test_key(
        &self,
        pic: Option<&ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
        is_key_up: bool,
    ) -> BOOL {
        if pic.is_none() {
            return FALSE;
        }

        let key = build_key_event(wparam, lparam, is_key_up);
        if is_key_up && !needs_keyup_ipc(key.virtual_key) {
            return FALSE;
        }

        let is_os_repeat = (lparam.0 & 0x4000_0000) != 0;
        let Ok(mut st) = self.state.lock() else {
            return FALSE;
        };

        if st.is_password || st.keyboard_disabled {
            return FALSE;
        }

        if !is_key_up {
            let prev = st
                .last_consumed_down
                .as_ref()
                .map(|p| (p.vk, p.scan_code, p.at.elapsed(), p.saw_key_up));
            if is_duplicate_keydown(prev, key.virtual_key, key.scan_code, is_os_repeat) {
                return TRUE;
            }
        }

        let Some(resp) = st.pipe.request(&IpcRequest::TestKey(key)) else {
            return FALSE;
        };

        if response_should_consume(&resp) {
            TRUE
        } else {
            FALSE
        }
    }

    fn process_key(
        &self,
        comp_sink: Option<ITfCompositionSink>,
        pic: Option<&ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
        is_key_up: bool,
    ) -> BOOL {
        if pic.is_none() {
            return FALSE;
        }

        let key = build_key_event(wparam, lparam, is_key_up);
        let is_os_repeat = (lparam.0 & 0x4000_0000) != 0;
        let (response, client_id, thread_mgr, doc_mgr) = match self.state.lock() {
            Ok(mut st) => {
                if st.is_password || st.keyboard_disabled {
                    return FALSE;
                }
                if is_key_up {
                    if let Some(ref mut prev) = st.last_consumed_down {
                        if prev.vk == key.virtual_key && prev.scan_code == key.scan_code {
                            prev.saw_key_up = true;
                        }
                    }
                    if !needs_keyup_ipc(key.virtual_key) {
                        return FALSE;
                    }
                } else {
                    let prev = st
                        .last_consumed_down
                        .as_ref()
                        .map(|p| (p.vk, p.scan_code, p.at.elapsed(), p.saw_key_up));
                    if is_duplicate_keydown(prev, key.virtual_key, key.scan_code, is_os_repeat) {
                        return TRUE;
                    }
                }

                let resp = st.pipe.request(&IpcRequest::Key(key));
                if let Some(ref r) = resp {
                    if !is_key_up && response_should_consume(r) && !is_modifier_vk(key.virtual_key)
                    {
                        st.last_consumed_down = Some(LastConsumedDown {
                            vk: key.virtual_key,
                            scan_code: key.scan_code,
                            at: Instant::now(),
                            saw_key_up: false,
                        });
                    }
                }
                (resp, st.client_id, st.thread_mgr.clone(), st.doc_mgr.clone())
            }
            Err(_) => return FALSE,
        };

        let Some(resp) = response else {
            return FALSE;
        };

        if !response_should_consume(&resp) {
            return FALSE;
        }

        self.apply_response(comp_sink, pic, client_id, thread_mgr.as_ref(), doc_mgr, resp);
        TRUE
    }

    fn apply_response(
        &self,
        comp_sink: Option<ITfCompositionSink>,
        pic: Option<&ITfContext>,
        client_id: u32,
        thread_mgr: Option<&ITfThreadMgr>,
        doc_mgr: Option<ITfDocumentMgr>,
        resp: IpcResponse,
    ) {
        let (commit_text, composition) = match resp {
            IpcResponse::StateUpdate {
                commit_text,
                composition,
                ..
            } => (commit_text, composition),
            IpcResponse::Action(KeyAction::Consumed { commit_text }) => (commit_text, None),
            _ => return,
        };

        let preedit = composition.as_ref().map(|c| c.preedit.clone());
        let caret_out = Arc::new(Mutex::new(None));

        if let Some(context) = pic {
            let session: ITfEditSession = DaimonEditSession::new(
                context.clone(),
                comp_sink,
                self.composition.clone(),
                EditSessionOp::ApplyState {
                    preedit,
                    commit_text,
                    caret_out: caret_out.clone(),
                },
            )
            .into();

            let _ = unsafe {
                context.RequestEditSession(client_id, &session, TF_ES_ASYNCDONTCARE | TF_ES_READWRITE)
            };
        }

        self.update_ui_element(thread_mgr, doc_mgr, composition.as_ref());

        if let Some(rect) = caret_out.lock().ok().and_then(|g| *g) {
            if let Ok(mut st) = self.state.lock() {
                let _ = st.pipe.request(&IpcRequest::UpdateCaret(rect));
            }
        }
    }

    fn update_ui_element(
        &self,
        thread_mgr: Option<&ITfThreadMgr>,
        doc_mgr: Option<ITfDocumentMgr>,
        composition: Option<&CompositionState>,
    ) {
        let Some(comp) = composition else {
            self.end_ui_element(thread_mgr);
            return;
        };

        if let Ok(mut data) = self.candidate_data.lock() {
            data.update(doc_mgr, comp);
        }

        let Some(tm) = thread_mgr else {
            return;
        };
        let Ok(ui_mgr) = tm.cast::<ITfUIElementMgr>() else {
            return;
        };

        let (elem_to_begin, existing_id) = match self.state.lock() {
            Ok(mut st) => {
                if let Some(id) = st.ui_element_id {
                    (None, Some(id))
                } else {
                    let elem = st.ui_element.get_or_insert_with(|| {
                        let cand: ITfCandidateListUIElement =
                            DaimonCandidateUiElement::new(self.candidate_data.clone()).into();
                        cand.into()
                    });
                    (Some(elem.clone()), None)
                }
            }
            Err(_) => return,
        };

        if let Some(id) = existing_id {
            let _ = unsafe { ui_mgr.UpdateUIElement(id) };
            return;
        }

        if let Some(elem) = elem_to_begin {
            let mut show = TRUE;
            let mut elem_id = 0u32;
            if unsafe { ui_mgr.BeginUIElement(&elem, &mut show, &mut elem_id) }.is_ok() {
                let _ = unsafe { elem.Show(show) };
                let host_renders_ui = !show.as_bool();
                if let Ok(mut st) = self.state.lock() {
                    st.ui_element_id = Some(elem_id);
                    if host_renders_ui {
                        st.host_renders_ui = true;
                        let _ = st.pipe.send_uiless_visibility(true);
                    } else if st.host_renders_ui {
                        st.host_renders_ui = false;
                        let _ = st.pipe.send_uiless_visibility(false);
                    }
                }
                let _ = unsafe { ui_mgr.UpdateUIElement(elem_id) };
            }
        }
    }

    fn end_ui_element(&self, thread_mgr: Option<&ITfThreadMgr>) {
        let (elem_id, notify_uiless_off) = match self.state.lock() {
            Ok(mut st) => {
                let id = st.ui_element_id.take();
                let was_host_ui = st.host_renders_ui;
                st.host_renders_ui = false;
                (id, id.is_some() || was_host_ui)
            }
            Err(_) => (None, false),
        };

        if let Ok(mut data) = self.candidate_data.lock() {
            data.clear();
        }

        if let (Some(id), Some(tm)) = (elem_id, thread_mgr) {
            if let Ok(ui_mgr) = tm.cast::<ITfUIElementMgr>() {
                let _ = unsafe { ui_mgr.EndUIElement(id) };
            }
        }

        if notify_uiless_off {
            if let Ok(mut st) = self.state.lock() {
                if st.pipe.is_connected() {
                    let _ = st.pipe.send_uiless_visibility(false);
                }
            }
        }
    }

    /// Cleans up local composition/key state and resets the daemon session when a
    /// document or context is tearing down. Never re-enters `RequestEditSession`
    /// on the dying document to prevent host deadlocks.
    fn clear_dying_context(&self, closing_doc: Option<&ITfDocumentMgr>) {
        let (should_clear, thread_mgr) = match self.state.lock() {
            Ok(mut st) => {
                let matches_active = match closing_doc {
                    Some(dm) => st.doc_mgr.as_ref().is_none_or(|active| active == dm),
                    None => true,
                };
                if !matches_active {
                    (false, None)
                } else {
                    st.last_consumed_down = None;
                    if let Some(dm) = closing_doc {
                        if st.doc_mgr.as_ref() == Some(dm) {
                            st.doc_mgr = None;
                            st.is_password = false;
                            st.keyboard_disabled = false;
                        }
                    }
                    let _ = st.pipe.request_if_connected(&IpcRequest::Reset);
                    (true, st.thread_mgr.clone())
                }
            }
            Err(_) => (false, None),
        };

        if !should_clear {
            return;
        }

        if let Ok(mut comp) = self.composition.lock() {
            *comp = None;
        }

        self.end_ui_element(thread_mgr.as_ref());
    }

    fn terminate_active_composition(&self, client_id: u32, doc_mgr: Option<&ITfDocumentMgr>) {
        let has_comp = self.composition.lock().map(|g| g.is_some()).unwrap_or(false);
        if !has_comp {
            return;
        }
        if let Some(dm) = doc_mgr {
            if let Ok(context) = unsafe { dm.GetTop() } {
                let session: ITfEditSession = DaimonEditSession::new(
                    context.clone(),
                    None,
                    self.composition.clone(),
                    EditSessionOp::EndComposition,
                )
                .into();
                let _ = unsafe {
                    context.RequestEditSession(client_id, &session, TF_ES_SYNC | TF_ES_READWRITE)
                };
            }
        }
        if let Ok(mut comp) = self.composition.lock() {
            *comp = None;
        }
    }
}

impl Drop for DaimonTextService {
    fn drop(&mut self) {
        dec_ref();
    }
}

impl ITfTextInputProcessor_Impl for DaimonTextService_Impl {
    fn Activate(&self, ptim: Option<&ITfThreadMgr>, tid: u32) -> Result<()> {
        ITfTextInputProcessorEx_Impl::ActivateEx(self, ptim, tid, 0)
    }

    fn Deactivate(&self) -> Result<()> {
        let res = catch_unwind(AssertUnwindSafe(|| {
            let (thread_mgr, doc_mgr, client_id, tm_cookie) = match self.state.lock() {
                Ok(mut st) => {
                    st.last_consumed_down = None;
                    st.is_password = false;
                    st.keyboard_disabled = false;
                    let tm = st.thread_mgr.take();
                    let dm = st.doc_mgr.take();
                    let cid = st.client_id;
                    let cookie = st.thread_mgr_sink_cookie;
                    st.client_id = TF_INVALID_COOKIE;
                    st.thread_mgr_sink_cookie = TF_INVALID_COOKIE;
                    (tm, dm, cid, cookie)
                }
                Err(_) => return Ok(()),
            };

            self.end_ui_element(thread_mgr.as_ref());
            if let Ok(mut st) = self.state.lock() {
                st.pipe.disconnect();
            }
            self.terminate_active_composition(client_id, doc_mgr.as_ref());

            if let Some(tm) = thread_mgr {
                if let Ok(ks_mgr) = tm.cast::<ITfKeystrokeMgr>() {
                    let _ = unsafe { ks_mgr.UnadviseKeyEventSink(client_id) };
                }
                if tm_cookie != TF_INVALID_COOKIE {
                    if let Ok(source) = tm.cast::<ITfSource>() {
                        let _ = unsafe { source.UnadviseSink(tm_cookie) };
                    }
                }
            }

            Ok(())
        }));
        res.unwrap_or_else(|_| Err(Error::from(E_FAIL)))
    }
}

impl ITfTextInputProcessorEx_Impl for DaimonTextService_Impl {
    fn ActivateEx(&self, ptim: Option<&ITfThreadMgr>, tid: u32, dwflags: u32) -> Result<()> {
        let res = catch_unwind(AssertUnwindSafe(|| {
            let tm = ptim.ok_or_else(|| Error::from(E_INVALIDARG))?.clone();
            let uiless_requested = (dwflags & TF_TMAE_UIELEMENTENABLEDONLY) != 0;

            let tm_sink: ITfThreadMgrEventSink = self.to_interface();
            let mut tm_cookie = TF_INVALID_COOKIE;
            if let Ok(source) = tm.cast::<ITfSource>() {
                if let Ok(cookie) =
                    unsafe { source.AdviseSink(&ITfThreadMgrEventSink::IID, &tm_sink) }
                {
                    tm_cookie = cookie;
                }
            }

            let key_sink: ITfKeyEventSink = self.to_interface();
            if let Ok(ks_mgr) = tm.cast::<ITfKeystrokeMgr>() {
                unsafe { ks_mgr.AdviseKeyEventSink(tid, &key_sink, TRUE)? };
            }

            let initial_focus = unsafe { tm.GetFocus().ok() };

            if let Ok(mut st) = self.state.lock() {
                st.thread_mgr = Some(tm);
                st.client_id = tid;
                st.thread_mgr_sink_cookie = tm_cookie;
                st.pipe.set_uiless_requested(uiless_requested);
                let _ = st.pipe.connect();
            }

            if initial_focus.is_some() {
                let comp_sink: ITfCompositionSink = self.to_interface();
                self.handle_focus_change(Some(comp_sink), initial_focus.as_ref());
            }

            Ok(())
        }));
        res.unwrap_or_else(|_| Err(Error::from(E_FAIL)))
    }
}

impl ITfThreadMgrEventSink_Impl for DaimonTextService_Impl {
    fn OnInitDocumentMgr(&self, _pdim: Option<&ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }

    fn OnUninitDocumentMgr(&self, pdim: Option<&ITfDocumentMgr>) -> Result<()> {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            self.clear_dying_context(pdim);
        }));
        Ok(())
    }

    fn OnSetFocus(
        &self,
        pdimfocus: Option<&ITfDocumentMgr>,
        _pdimprevfocus: Option<&ITfDocumentMgr>,
    ) -> Result<()> {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let comp_sink: ITfCompositionSink = self.to_interface();
            self.handle_focus_change(Some(comp_sink), pdimfocus);
        }));
        Ok(())
    }

    fn OnPushContext(&self, _pic: Option<&ITfContext>) -> Result<()> {
        Ok(())
    }

    fn OnPopContext(&self, _pic: Option<&ITfContext>) -> Result<()> {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            self.clear_dying_context(None);
        }));
        Ok(())
    }
}

impl ITfKeyEventSink_Impl for DaimonTextService_Impl {
    fn OnSetFocus(&self, fforeground: BOOL) -> Result<()> {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(mut st) = self.state.lock() {
                let is_password = st.is_password;
                let _ = st.pipe.request(&IpcRequest::FocusChanged {
                    has_focus: fforeground.as_bool(),
                    is_password,
                });
            }
        }));
        Ok(())
    }

    fn OnTestKeyDown(
        &self,
        pic: Option<&ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Result<BOOL> {
        if pic.is_none() {
            return Ok(FALSE);
        }
        let res = catch_unwind(AssertUnwindSafe(|| {
            self.test_key(pic, wparam, lparam, false)
        }));
        Ok(res.unwrap_or(FALSE))
    }

    fn OnTestKeyUp(
        &self,
        pic: Option<&ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Result<BOOL> {
        if pic.is_none() {
            return Ok(FALSE);
        }
        let res = catch_unwind(AssertUnwindSafe(|| {
            self.test_key(pic, wparam, lparam, true)
        }));
        Ok(res.unwrap_or(FALSE))
    }

    fn OnKeyDown(
        &self,
        pic: Option<&ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Result<BOOL> {
        if pic.is_none() {
            return Ok(FALSE);
        }
        let res = catch_unwind(AssertUnwindSafe(|| {
            let comp_sink: ITfCompositionSink = self.to_interface();
            self.process_key(Some(comp_sink), pic, wparam, lparam, false)
        }));
        Ok(res.unwrap_or(FALSE))
    }

    fn OnKeyUp(
        &self,
        pic: Option<&ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Result<BOOL> {
        if pic.is_none() {
            return Ok(FALSE);
        }
        let res = catch_unwind(AssertUnwindSafe(|| {
            let comp_sink: ITfCompositionSink = self.to_interface();
            self.process_key(Some(comp_sink), pic, wparam, lparam, true)
        }));
        Ok(res.unwrap_or(FALSE))
    }

    fn OnPreservedKey(&self, _pic: Option<&ITfContext>, _rguid: *const GUID) -> Result<BOOL> {
        Ok(FALSE)
    }
}

impl ITfCompositionSink_Impl for DaimonTextService_Impl {
    fn OnCompositionTerminated(
        &self,
        _ecwrite: u32,
        _pcomposition: Option<&ITfComposition>,
    ) -> Result<()> {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(mut comp) = self.composition.lock() {
                *comp = None;
            }
            let thread_mgr = self.state.lock().ok().and_then(|mut st| {
                st.last_consumed_down = None;
                let _ = st.pipe.request(&IpcRequest::Reset);
                st.thread_mgr.clone()
            });
            self.end_ui_element(thread_mgr.as_ref());
        }));
        Ok(())
    }
}

fn build_key_event(wparam: WPARAM, lparam: LPARAM, is_key_up: bool) -> KeyEvent {
    let virtual_key = (wparam.0 & 0xFFFF) as u16;
    // Preserve scan code (bits 16..=23) and extended-key bit (bit 24) so Left/Right
    // Shift (0x2A / 0x36) and Left/Right Alt (0x38 / 0x138) can be distinguished.
    let scan_code = ((lparam.0 >> 16) & 0x1FF) as u16;

    let mut mods = 0u8;
    if is_key_down(VK_SHIFT.0 as i32) {
        mods |= modifiers::SHIFT;
    }
    if is_key_down(VK_CONTROL.0 as i32) {
        mods |= modifiers::CTRL;
    }
    if is_key_down(VK_MENU.0 as i32) {
        mods |= modifiers::ALT;
    }
    if is_key_toggled(VK_CAPITAL.0 as i32) {
        mods |= modifiers::CAPS_LOCK;
    }

    KeyEvent {
        virtual_key,
        scan_code,
        modifiers: mods,
        is_key_up,
    }
}

fn is_key_down(vk: i32) -> bool {
    unsafe { GetKeyState(vk) < 0 }
}

fn is_key_toggled(vk: i32) -> bool {
    unsafe { (GetKeyState(vk) & 1) != 0 }
}

fn response_should_consume(resp: &IpcResponse) -> bool {
    match resp {
        IpcResponse::StateUpdate {
            consume,
            commit_text,
            ..
        } => *consume || commit_text.is_some(),
        IpcResponse::Action(KeyAction::Consumed { .. }) => true,
        IpcResponse::Action(KeyAction::PassThrough)
        | IpcResponse::Ack(_)
        | IpcResponse::Ok
        | IpcResponse::Stats(_)
        | IpcResponse::AiTestResult { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_keydown_shield_catches_cef_and_allows_human_taps() {
        let vk_n = b'N' as u16;
        let scan_n = 0x31u16;

        // Hard window (<16ms) catches double delivery even if keyup arrived in between.
        assert!(is_duplicate_keydown(
            Some((vk_n, scan_n, Duration::from_millis(8), true)),
            vk_n,
            scan_n,
            false
        ));
        // Missing keyup window (<40ms) catches Steam/CEF duplicate keydown.
        assert!(is_duplicate_keydown(
            Some((vk_n, scan_n, Duration::from_millis(32), false)),
            vk_n,
            scan_n,
            false
        ));
        // OS auto-repeat (bit 30) is never suppressed.
        assert!(!is_duplicate_keydown(
            Some((vk_n, scan_n, Duration::from_millis(5), false)),
            vk_n,
            scan_n,
            true
        ));
        // Normal human double-tap (>=50ms) passes cleanly.
        assert!(!is_duplicate_keydown(
            Some((vk_n, scan_n, Duration::from_millis(55), false)),
            vk_n,
            scan_n,
            false
        ));
        // Different key passes immediately.
        assert!(!is_duplicate_keydown(
            Some((vk_n, scan_n, Duration::from_millis(4), false)),
            b'I' as u16,
            0x17,
            false
        ));
    }
}
