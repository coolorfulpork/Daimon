use std::sync::{Arc, Mutex};

use daimon_ipc::protocol::CompositionState;
use windows::Win32::Foundation::{BOOL, E_FAIL, E_INVALIDARG};
use windows::Win32::UI::TextServices::{
    ITfCandidateListUIElement, ITfCandidateListUIElement_Impl, ITfDocumentMgr, ITfUIElement_Impl,
    TF_CLUIE_COUNT, TF_CLUIE_CURRENTPAGE, TF_CLUIE_DOCUMENTMGR, TF_CLUIE_PAGEINDEX,
    TF_CLUIE_SELECTION, TF_CLUIE_STRING,
};
use windows_core::{implement, BSTR, Error, GUID, Result};

/// Unique UIElement GUID identifying Daimon's candidate list in TSF UILess mode.
pub const GUID_DAIMON_CANDIDATE_UI_ELEMENT: GUID =
    GUID::from_u128(0x7c3e_92a4_1f6b_4d08_b5e2_3a7d_8c91_6f40);

const UPDATED_FLAGS_ALL: u32 = TF_CLUIE_DOCUMENTMGR
    | TF_CLUIE_COUNT
    | TF_CLUIE_SELECTION
    | TF_CLUIE_STRING
    | TF_CLUIE_PAGEINDEX
    | TF_CLUIE_CURRENTPAGE;

#[derive(Default)]
pub struct CandidateUiData {
    document_mgr: Option<ITfDocumentMgr>,
    candidates: Vec<String>,
    selected: u32,
    page_index: u32,
    total_candidates: u32,
    page_size: u32,
    shown: bool,
    updated_flags: u32,
}

impl CandidateUiData {
    pub fn update(&mut self, doc_mgr: Option<ITfDocumentMgr>, state: &CompositionState) {
        self.document_mgr = doc_mgr;
        self.candidates = state.candidates.iter().map(|c| c.text.clone()).collect();
        self.selected = if self.candidates.is_empty() {
            0
        } else {
            (state.selected as usize).min(self.candidates.len() - 1) as u32
        };
        self.page_index = state.page_index as u32;
        self.page_size = (state.page_size as u32).clamp(1, 9);
        self.total_candidates = (state.total_candidates as u32).max(self.candidates.len() as u32);
        self.updated_flags = UPDATED_FLAGS_ALL;
    }

    pub fn clear(&mut self) {
        self.candidates.clear();
        self.selected = 0;
        self.page_index = 0;
        self.total_candidates = 0;
        self.page_size = 7;
        self.updated_flags = UPDATED_FLAGS_ALL;
    }
}

/// Minimal TSF UIElement reporting candidate list state for UILess hosts and games.
#[implement(ITfCandidateListUIElement)]
pub struct DaimonCandidateUiElement {
    data: Arc<Mutex<CandidateUiData>>,
}

impl DaimonCandidateUiElement {
    pub fn new(data: Arc<Mutex<CandidateUiData>>) -> Self {
        Self { data }
    }
}

impl ITfUIElement_Impl for DaimonCandidateUiElement_Impl {
    fn GetDescription(&self) -> Result<BSTR> {
        Ok(BSTR::from("Daimon IME Candidate List"))
    }

    fn GetGUID(&self) -> Result<GUID> {
        Ok(GUID_DAIMON_CANDIDATE_UI_ELEMENT)
    }

    fn Show(&self, bshow: BOOL) -> Result<()> {
        if let Ok(mut guard) = self.data.lock() {
            guard.shown = bshow.as_bool();
        }
        Ok(())
    }

    fn IsShown(&self) -> Result<BOOL> {
        let shown = self.data.lock().map(|g| g.shown).unwrap_or(false);
        Ok(BOOL::from(shown))
    }
}

impl ITfCandidateListUIElement_Impl for DaimonCandidateUiElement_Impl {
    fn GetUpdatedFlags(&self) -> Result<u32> {
        let flags = self.data.lock().map(|g| g.updated_flags).unwrap_or(0);
        Ok(flags)
    }

    fn GetDocumentMgr(&self) -> Result<ITfDocumentMgr> {
        let guard = self.data.lock().map_err(|_| Error::from(E_FAIL))?;
        guard.document_mgr.clone().ok_or_else(|| Error::from(E_FAIL))
    }

    fn GetCount(&self) -> Result<u32> {
        let count = self.data.lock().map(|g| g.candidates.len() as u32).unwrap_or(0);
        Ok(count)
    }

    fn GetSelection(&self) -> Result<u32> {
        let sel = self.data.lock().map(|g| g.selected).unwrap_or(0);
        Ok(sel)
    }

    fn GetString(&self, uindex: u32) -> Result<BSTR> {
        let guard = self.data.lock().map_err(|_| Error::from(E_FAIL))?;
        let text = guard
            .candidates
            .get(uindex as usize)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
        Ok(BSTR::from(text.as_str()))
    }

    fn GetPageIndex(&self, pindex: *mut u32, usize: u32, pupagecnt: *mut u32) -> Result<()> {
        if pupagecnt.is_null() {
            return Err(Error::from(E_INVALIDARG));
        }

        let (total, page_sz, is_empty) = self
            .data
            .lock()
            .map(|g| (g.total_candidates, g.page_size.max(1), g.candidates.is_empty()))
            .unwrap_or((0, 7, true));
        if is_empty {
            unsafe {
                *pupagecnt = 0;
            }
            return Ok(());
        }

        let page_count = total.div_ceil(page_sz).max(1);
        if !pindex.is_null() && usize > 0 {
            let write_cnt = page_count.min(usize);
            for i in 0..write_cnt {
                unsafe {
                    *pindex.add(i as usize) = i * page_sz;
                }
            }
        }
        unsafe {
            *pupagecnt = page_count;
        }
        Ok(())
    }

    fn SetPageIndex(&self, _pindex: *const u32, _upagecnt: u32) -> Result<()> {
        Ok(())
    }

    fn GetCurrentPage(&self) -> Result<u32> {
        let page = self.data.lock().map(|g| g.page_index).unwrap_or(0);
        Ok(page)
    }
}
