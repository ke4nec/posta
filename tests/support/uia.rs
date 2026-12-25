#![allow(non_upper_case_globals)]

use std::{
    ffi::c_void,
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
            DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, InvalidateRect, ReleaseDC,
            SelectObject,
        },
        Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        },
        UI::{
            Accessibility::{
                CUIAutomation, IUIAutomation, IUIAutomationElement,
                IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
                IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern,
                IUIAutomationValuePattern, ToggleState_On, TreeScope_Descendants,
                UIA_ButtonControlTypeId, UIA_CONTROLTYPE_ID, UIA_CheckBoxControlTypeId,
                UIA_ComboBoxControlTypeId, UIA_EditControlTypeId, UIA_ExpandCollapsePatternId,
                UIA_HyperlinkControlTypeId, UIA_InvokePatternId, UIA_ListItemControlTypeId,
                UIA_MenuItemControlTypeId, UIA_RadioButtonControlTypeId,
                UIA_SelectionItemPatternId, UIA_TabItemControlTypeId, UIA_TextControlTypeId,
                UIA_TogglePatternId, UIA_TreeItemControlTypeId, UIA_ValuePatternId,
            },
            WindowsAndMessaging::{
                EnumWindows, GetClientRect, GetWindowTextW, GetWindowThreadProcessId, IsWindow,
                IsWindowVisible, PostMessageW, WM_CLOSE, WM_KEYDOWN, WM_KEYUP, WM_NULL,
            },
        },
    },
    core::{BOOL, BSTR},
};

const PW_CLIENTONLY_FLAG: u32 = 0x00000001;
const PW_RENDERFULLCONTENT_FLAG: u32 = 0x00000002;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlKind {
    Any,
    Clickable,
    Button,
    Edit,
    CheckBox,
    ComboBox,
    ListItem,
    Link,
    MenuItem,
    TabItem,
    Text,
}

impl ControlKind {
    pub fn matches(self, control_type: UIA_CONTROLTYPE_ID) -> bool {
        match self {
            Self::Any => true,
            Self::Clickable => matches!(
                control_type,
                UIA_ButtonControlTypeId
                    | UIA_CheckBoxControlTypeId
                    | UIA_ComboBoxControlTypeId
                    | UIA_ListItemControlTypeId
                    | UIA_MenuItemControlTypeId
                    | UIA_TabItemControlTypeId
                    | UIA_RadioButtonControlTypeId
                    | UIA_HyperlinkControlTypeId
                    | UIA_TreeItemControlTypeId
            ),
            Self::Button => control_type == UIA_ButtonControlTypeId,
            Self::Edit => control_type == UIA_EditControlTypeId,
            Self::CheckBox => control_type == UIA_CheckBoxControlTypeId,
            Self::ComboBox => control_type == UIA_ComboBoxControlTypeId,
            Self::ListItem => control_type == UIA_ListItemControlTypeId,
            Self::Link => control_type == UIA_HyperlinkControlTypeId,
            Self::MenuItem => control_type == UIA_MenuItemControlTypeId,
            Self::TabItem => control_type == UIA_TabItemControlTypeId,
            Self::Text => control_type == UIA_TextControlTypeId,
        }
    }
}

pub fn control_type_label(id: UIA_CONTROLTYPE_ID) -> &'static str {
    match id {
        UIA_ButtonControlTypeId => "Button",
        UIA_EditControlTypeId => "Edit",
        UIA_CheckBoxControlTypeId => "CheckBox",
        UIA_ComboBoxControlTypeId => "ComboBox",
        UIA_ListItemControlTypeId => "ListItem",
        UIA_MenuItemControlTypeId => "MenuItem",
        UIA_TabItemControlTypeId => "TabItem",
        UIA_RadioButtonControlTypeId => "Radio",
        UIA_HyperlinkControlTypeId => "Link",
        UIA_TreeItemControlTypeId => "TreeItem",
        UIA_TextControlTypeId => "Text",
        _ => "Other",
    }
}

#[derive(Clone, Debug)]
pub struct NodeSnapshot {
    pub kind: &'static str,
    pub control_type: UIA_CONTROLTYPE_ID,
    pub name: String,
    pub value: Option<String>,
    pub enabled: bool,
    pub toggled: Option<bool>,
    pub selected: Option<bool>,
}

pub struct UiaClient {
    automation: IUIAutomation,
}

impl UiaClient {
    pub fn new() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                    .expect("initialize Windows IUIAutomation");
            Self { automation }
        }
    }

    pub fn root_for_hwnd(&self, raw_hwnd: isize) -> Option<IUIAutomationElement> {
        let hwnd = HWND(raw_hwnd as *mut c_void);
        unsafe { self.automation.ElementFromHandle(hwnd).ok() }
    }

    pub fn descendants(&self, raw_hwnd: isize) -> Vec<(IUIAutomationElement, NodeSnapshot)> {
        let Some(root) = self.root_for_hwnd(raw_hwnd) else {
            return Vec::new();
        };
        unsafe {
            let Ok(cond) = self.automation.CreateTrueCondition() else {
                return Vec::new();
            };
            let Ok(array) = root.FindAll(TreeScope_Descendants, &cond) else {
                return Vec::new();
            };
            let len = array.Length().unwrap_or(0);
            let mut out = Vec::with_capacity(len.max(0) as usize);
            for i in 0..len {
                if let Ok(el) = array.GetElement(i) {
                    let snap = snapshot_element(&el);
                    out.push((el, snap));
                }
            }
            out
        }
    }

    /// 唤醒目标窗口的 AccessKit 无障碍适配器并等待 UIA 子树填充完成。
    pub fn wait_for_tree(&self, raw_hwnd: isize, timeout: Duration) -> Vec<NodeSnapshot> {
        let start = Instant::now();
        loop {
            let nodes = self.descendants(raw_hwnd);
            if !nodes.is_empty() {
                return nodes.into_iter().map(|(_, s)| s).collect();
            }
            if start.elapsed() >= timeout {
                return Vec::new();
            }
            nudge_window(raw_hwnd);
            thread::sleep(Duration::from_millis(30));
        }
    }

    pub fn dump_tree(&self, raw_hwnd: isize) -> String {
        let nodes = self.descendants(raw_hwnd);
        if nodes.is_empty() {
            return "<empty UIA tree>".to_owned();
        }
        let mut lines = Vec::with_capacity(nodes.len());
        for (idx, (_, s)) in nodes.into_iter().enumerate() {
            let mut line = format!("[{idx:03}] {:<9} name={:?}", s.kind, s.name);
            if let Some(val) = &s.value
                && !val.is_empty()
            {
                line.push_str(&format!(" value={val:?}"));
            }
            if !s.enabled {
                line.push_str(" [disabled]");
            }
            if let Some(t) = s.toggled {
                line.push_str(&format!(" [toggled={t}]"));
            }
            if let Some(sel) = s.selected
                && sel
            {
                line.push_str(" [selected]");
            }
            lines.push(line);
        }
        lines.join("\n")
    }
}

fn snapshot_element(el: &IUIAutomationElement) -> NodeSnapshot {
    unsafe {
        let control_type = el.CurrentControlType().unwrap_or_default();
        let name = el.CurrentName().map(|b| b.to_string()).unwrap_or_default();
        let enabled = el.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(true);
        let value = el
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .ok()
            .and_then(|p| p.CurrentValue().ok())
            .map(|b| b.to_string());
        let toggled = el
            .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            .ok()
            .and_then(|p| p.CurrentToggleState().ok())
            .map(|state| state == ToggleState_On);
        let selected = el
            .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
            .ok()
            .and_then(|p| p.CurrentIsSelected().ok())
            .map(|b| b.as_bool());
        NodeSnapshot {
            kind: control_type_label(control_type),
            control_type,
            name,
            value,
            enabled,
            toggled,
            selected,
        }
    }
}

pub fn invoke_element(el: &IUIAutomationElement, raw_hwnd: isize) -> Result<(), String> {
    unsafe {
        if let Ok(invoke) =
            el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
        {
            return invoke
                .Invoke()
                .map_err(|e| format!("InvokePattern::Invoke failed: {e}"));
        }
        if let Ok(toggle) =
            el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
        {
            return toggle
                .Toggle()
                .map_err(|e| format!("TogglePattern::Toggle failed: {e}"));
        }
        if let Ok(select) =
            el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
        {
            return select
                .Select()
                .map_err(|e| format!("SelectionItemPattern::Select failed: {e}"));
        }
        // CPUI's `Select` (Role::ComboBox) exposes ExpandCollapsePattern via AccessKit,
        // while handling activation via Enter/Space once focused.
        if el.CurrentControlType().ok() == Some(UIA_ComboBoxControlTypeId)
            || el
                .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                    UIA_ExpandCollapsePatternId,
                )
                .is_ok()
        {
            el.SetFocus()
                .map_err(|e| format!("ComboBox SetFocus failed: {e}"))?;
            nudge_window(raw_hwnd);
            thread::sleep(Duration::from_millis(40));
            post_virtual_key(raw_hwnd, 0x0D); // VK_RETURN toggles CPUI popup_button
            return Ok(());
        }
        Err(
            "Element exposes no clickable UIA pattern (Invoke/Toggle/SelectionItem/ComboBox)"
                .to_owned(),
        )
    }
}

pub fn set_element_value(el: &IUIAutomationElement, text: &str) -> Result<(), String> {
    unsafe {
        let _ = el.SetFocus();
        let pattern = el
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .map_err(|e| format!("Element does not support ValuePattern: {e}"))?;
        pattern
            .SetValue(&BSTR::from(text))
            .map_err(|e| format!("ValuePattern::SetValue failed: {e}"))
    }
}

pub fn focus_element(el: &IUIAutomationElement) -> Result<(), String> {
    unsafe { el.SetFocus().map_err(|e| format!("SetFocus failed: {e}")) }
}

pub fn find_process_windows(pid: u32, require_visible: bool) -> Vec<isize> {
    struct SearchCtx {
        pid: u32,
        require_visible: bool,
        found: Vec<isize>,
    }

    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            let ctx = &mut *(lparam.0 as *mut SearchCtx);
            let mut owner_pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut owner_pid));
            if owner_pid == ctx.pid {
                let visible = IsWindowVisible(hwnd).as_bool();
                if !ctx.require_visible || visible {
                    let mut buf = [0u16; 128];
                    let len = GetWindowTextW(hwnd, &mut buf);
                    let title = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
                    // Match main CPUI window ("Posta") while ignoring internal helper/IME/tray message windows
                    if title.contains("Posta") {
                        ctx.found.push(hwnd.0 as isize);
                    }
                }
            }
            BOOL(1)
        }
    }

    let mut ctx = SearchCtx {
        pid,
        require_visible,
        found: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(callback), LPARAM((&raw mut ctx) as isize));
    }
    ctx.found
}

pub fn is_window_alive(raw_hwnd: isize) -> bool {
    let hwnd = HWND(raw_hwnd as *mut c_void);
    unsafe { IsWindow(Some(hwnd)).as_bool() }
}

pub fn is_window_visible(raw_hwnd: isize) -> bool {
    let hwnd = HWND(raw_hwnd as *mut c_void);
    unsafe { IsWindow(Some(hwnd)).as_bool() && IsWindowVisible(hwnd).as_bool() }
}

pub fn nudge_window(raw_hwnd: isize) {
    let hwnd = HWND(raw_hwnd as *mut c_void);
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    }
}

pub fn post_close(raw_hwnd: isize) {
    let hwnd = HWND(raw_hwnd as *mut c_void);
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

pub fn post_virtual_key(raw_hwnd: isize, vk: u16) {
    let hwnd = HWND(raw_hwnd as *mut c_void);
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(vk as usize), LPARAM(1));
        let _ = PostMessageW(
            Some(hwnd),
            WM_KEYUP,
            WPARAM(vk as usize),
            LPARAM((1usize << 30) as isize | (1usize << 31) as isize | 1),
        );
    }
}

/// 将原生窗口客户区光栅化捕获为 PNG 文件，便于视觉审查与失败留证。
pub fn capture_window_png(raw_hwnd: isize, output: &Path) -> Result<(), String> {
    let hwnd = HWND(raw_hwnd as *mut c_void);
    unsafe {
        let mut rect = RECT::default();
        GetClientRect(hwnd, &mut rect).map_err(|e| format!("GetClientRect: {e}"))?;
        let width = (rect.right - rect.left).max(0) as u32;
        let height = (rect.bottom - rect.top).max(0) as u32;
        if width == 0 || height == 0 {
            return Err("Window client area is 0x0".to_owned());
        }

        let screen_dc = GetDC(Some(hwnd));
        if screen_dc.is_invalid() {
            return Err("GetDC failed".to_owned());
        }
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bmp = CreateCompatibleBitmap(screen_dc, width as i32, height as i32);
        let old = SelectObject(mem_dc, bmp.into());

        let flags = PRINT_WINDOW_FLAGS(PW_CLIENTONLY_FLAG | PW_RENDERFULLCONTENT_FLAG);
        let ok = PrintWindow(hwnd, mem_dc, flags).as_bool();

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (width * height * 4) as usize];
        let lines = GetDIBits(
            mem_dc,
            bmp,
            0,
            height,
            Some(bgra.as_mut_ptr().cast()),
            &mut bmi,
            DIB_RGB_COLORS,
        );

        let _ = SelectObject(mem_dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(Some(hwnd), screen_dc);

        if !ok || lines == 0 {
            return Err(format!(
                "PrintWindow/GetDIBits failed (ok={ok}, lines={lines})"
            ));
        }

        // Convert BGRA -> RGBA
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }

        if let Some(parent) = output.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let file = fs::File::create(output).map_err(|e| format!("create png: {e}"))?;
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("png header: {e}"))?;
        writer
            .write_image_data(&bgra)
            .map_err(|e| format!("png data: {e}"))?;
        Ok(())
    }
}
