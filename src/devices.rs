//! Finds the Plug-and-Play nodes of the XInput pads through the Configuration Manager, tells real pads from
//! virtual ones, and lists the nodes HidHide has to hide for a pad to disappear from games.
//!
//! HidHide filters three device classes (HIDClass, XnaComposite, XboxComposite) and matches the instance path of
//! the node being opened exactly. A pad is several nodes (the USB device, the XInput interface, HID collections...),
//! so every node of the pad that belongs to one of those classes is hidden.

use crate::win::{from_wide, multi_sz_parse, wide};
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Child, CM_Get_DevNode_PropertyW, CM_Get_DevNode_Status, CM_Get_Device_IDW, CM_Get_Device_ID_ListW,
    CM_Get_Device_ID_List_SizeW, CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_PropertyW, CM_Get_Parent, CM_Get_Sibling, CM_Locate_DevNodeW, CR_SUCCESS,
};
use windows_sys::Win32::Devices::Properties::{
    DEVPKEY_Device_Class, DEVPKEY_Device_ClassGuid, DEVPKEY_Device_ContainerId, DEVPKEY_Device_DeviceDesc,
    DEVPKEY_Device_InstanceId, DEVPKEY_Device_Service, DEVPROPTYPE,
};
use windows_sys::Win32::Foundation::DEVPROPKEY;

const CM_GET_DEVICE_INTERFACE_LIST_PRESENT: u32 = 0;
const CM_GETIDLIST_FILTER_PRESENT: u32 = 0x100;
const CM_GETIDLIST_FILTER_CLASS: u32 = 0x200;
const CM_LOCATE_DEVNODE_NORMAL: u32 = 0;
const DN_STARTED: u32 = 0x8;
const DN_HAS_PROBLEM: u32 = 0x400;

/// The interface every XInput device exposes (XUSB).
const GUID_DEVINTERFACE_XUSB: GUID = GUID { data1: 0xEC87F1E3, data2: 0xC13B, data3: 0x4100, data4: [0xB5, 0xF7, 0x8B, 0x84, 0xD5, 0x42, 0x60, 0xCB] };

const CLASS_HID: &str = "{745a17a0-74d3-11d0-b6fe-00a0c90f57da}";
const CLASS_XNA_COMPOSITE: &str = "{d61ca365-5af4-4486-998b-9db4734c6ca3}";
const CLASS_XBOX_COMPOSITE: &str = "{05f5cfe2-4733-4950-a6bb-07aad01a3a84}";
const SYSTEM_CONTAINER: &str = "{00000000-0000-0000-ffff-ffffffffffff}";
const NULL_GUID: &str = "{00000000-0000-0000-0000-000000000000}";

/// The device classes HidHide attaches its filter to: hiding any other node does nothing.
pub fn is_filterable_class(class_guid: &str) -> bool {
    [CLASS_HID, CLASS_XNA_COMPOSITE, CLASS_XBOX_COMPOSITE].iter().any(|c| c.eq_ignore_ascii_case(class_guid))
}

fn guid_string(g: &GUID) -> String {
    format!(
        "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
        g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2], g.data4[3], g.data4[4], g.data4[5], g.data4[6], g.data4[7]
    )
}

/// One Plug-and-Play node.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Node {
    pub id: String,
    pub class: String,
    pub class_guid: String,
    pub desc: String,
    pub service: String,
    pub container: String,
    pub started: bool,
    pub problem: u32,
}

impl Node {
    pub fn describe(&self) -> String {
        let state = if self.problem != 0 {
            format!("problem {}", self.problem)
        } else if self.started {
            "started".to_string()
        } else {
            "stopped".to_string()
        };
        format!("{}  [{}{}]  {}  ({state})", self.id, self.class, if self.service.is_empty() { String::new() } else { format!(", {}", self.service) }, self.desc)
    }
}

fn locate(id: &str) -> Option<u32> {
    let w = wide(id);
    let mut dn = 0u32;
    (unsafe { CM_Locate_DevNodeW(&mut dn, w.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } == CR_SUCCESS).then_some(dn)
}

fn id_of(dn: u32) -> Option<String> {
    let mut buf = [0u16; 512];
    (unsafe { CM_Get_Device_IDW(dn, buf.as_mut_ptr(), buf.len() as u32, 0) } == CR_SUCCESS).then(|| from_wide(&buf))
}

fn prop_raw(dn: u32, key: &DEVPROPKEY) -> Option<Vec<u8>> {
    let mut ty: DEVPROPTYPE = 0;
    let mut size = 0u32;
    unsafe {
        CM_Get_DevNode_PropertyW(dn, key, &mut ty, std::ptr::null_mut(), &mut size, 0);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        (CM_Get_DevNode_PropertyW(dn, key, &mut ty, buf.as_mut_ptr(), &mut size, 0) == CR_SUCCESS).then(|| {
            buf.truncate(size as usize);
            buf
        })
    }
}

fn prop_string(dn: u32, key: &DEVPROPKEY) -> String {
    prop_raw(dn, key)
        .map(|b| {
            let w: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            from_wide(&w)
        })
        .unwrap_or_default()
}

fn prop_guid(dn: u32, key: &DEVPROPKEY) -> String {
    match prop_raw(dn, key) {
        Some(b) if b.len() >= 16 => {
            let g = GUID {
                data1: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                data2: u16::from_le_bytes([b[4], b[5]]),
                data3: u16::from_le_bytes([b[6], b[7]]),
                data4: [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]],
            };
            guid_string(&g)
        }
        _ => String::new(),
    }
}

fn node_of(dn: u32) -> Node {
    let (mut status, mut problem) = (0u32, 0u32);
    let ok = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, dn, 0) } == CR_SUCCESS;
    Node {
        id: id_of(dn).unwrap_or_default(),
        class: prop_string(dn, &DEVPKEY_Device_Class),
        class_guid: prop_guid(dn, &DEVPKEY_Device_ClassGuid),
        desc: prop_string(dn, &DEVPKEY_Device_DeviceDesc),
        service: prop_string(dn, &DEVPKEY_Device_Service),
        container: prop_guid(dn, &DEVPKEY_Device_ContainerId),
        started: ok && status & DN_STARTED != 0,
        problem: if ok && status & DN_HAS_PROBLEM != 0 { problem } else { 0 },
    }
}

fn parent(dn: u32) -> Option<u32> {
    let mut p = 0u32;
    (unsafe { CM_Get_Parent(&mut p, dn, 0) } == CR_SUCCESS).then_some(p)
}

fn children(dn: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut c = 0u32;
    if unsafe { CM_Get_Child(&mut c, dn, 0) } != CR_SUCCESS {
        return out;
    }
    out.push(c);
    loop {
        let mut s = 0u32;
        if unsafe { CM_Get_Sibling(&mut s, c, 0) } != CR_SUCCESS || out.len() > 256 {
            break;
        }
        out.push(s);
        c = s;
    }
    out
}

fn subtree(dn: u32, depth: u32, out: &mut Vec<Node>) {
    out.push(node_of(dn));
    if depth >= 8 || out.len() > 256 {
        return;
    }
    for c in children(dn) {
        subtree(c, depth + 1, out);
    }
}

/// Instance ids of the present nodes that expose the XUSB (XInput) interface.
fn xusb_nodes() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut len = 0u32;
        if CM_Get_Device_Interface_List_SizeW(&mut len, &GUID_DEVINTERFACE_XUSB, std::ptr::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS || len <= 1 {
            return out;
        }
        let mut buf = vec![0u16; len as usize + 64];
        if CM_Get_Device_Interface_ListW(&GUID_DEVINTERFACE_XUSB, std::ptr::null(), buf.as_mut_ptr(), buf.len() as u32, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return out;
        }
        for iface in multi_sz_parse(&buf) {
            let w = wide(&iface);
            let mut ty: DEVPROPTYPE = 0;
            let mut id = [0u16; 512];
            let mut size = (id.len() * 2) as u32;
            if CM_Get_Device_Interface_PropertyW(w.as_ptr(), &DEVPKEY_Device_InstanceId, &mut ty, id.as_mut_ptr() as *mut u8, &mut size, 0) == CR_SUCCESS {
                let s = from_wide(&id);
                if !s.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(&s)) {
                    out.push(s);
                }
            }
        }
    }
    out
}

/// Instance ids of the present HID nodes marked as XInput-compatible (`&IG_xx` in the id).
fn ig_hid_nodes() -> Vec<String> {
    let filter = wide(CLASS_HID);
    let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
    unsafe {
        let mut len = 0u32;
        if CM_Get_Device_ID_List_SizeW(&mut len, filter.as_ptr(), flags) != CR_SUCCESS || len <= 1 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize + 64];
        if CM_Get_Device_ID_ListW(filter.as_ptr(), buf.as_mut_ptr(), buf.len() as u32, flags) != CR_SUCCESS {
            return Vec::new();
        }
        multi_sz_parse(&buf).into_iter().filter(|id| id.to_ascii_uppercase().contains("&IG_")).collect()
    }
}

/// True for an ancestor that makes everything below it a virtual device: a root-enumerated software bus
/// (ViGEmBus is `ROOT\SYSTEM\000x`), HIDMaestro, or a software device. NOT any `ROOT\` node: every real device
/// of the PC also descends from one (`ROOT\ACPI_HAL\0000`, the machine itself).
pub fn is_virtual_ancestor(id: &str, service: &str) -> bool {
    let up = id.to_ascii_uppercase();
    if service.eq_ignore_ascii_case("ViGEmBus") || up.contains("VIGEM") || up.contains("HIDMAESTRO") || up.starts_with("SWD\\") {
        return true;
    }
    up.starts_with("ROOT\\") && !up.starts_with("ROOT\\ACPI_HAL") && !up.starts_with("ROOT\\ACPI")
}

/// USB or Bluetooth vendor/product ids found in an instance id.
pub fn extract_ids(id: &str) -> Option<(u16, u16)> {
    let up = id.to_ascii_uppercase();
    let hex4 = |s: &str| (s.len() >= 4 && s.is_char_boundary(4)).then(|| u16::from_str_radix(&s[..4], 16).ok()).flatten();
    if let Some(v) = up.find("VID_") {
        if let Some(p) = up[v..].find("PID_") {
            if let (Some(vid), Some(pid)) = (hex4(&up[v + 4..]), hex4(&up[v + p + 4..])) {
                return Some((vid, pid));
            }
        }
    }
    // Bluetooth form: VID&0002045E_PID&0B13
    if let Some(v) = up.find("VID&") {
        let rest = &up[v + 4..];
        if let Some(p) = rest.find("_PID&") {
            if p >= 4 && rest.is_char_boundary(p - 4) {
                if let (Some(vid), Some(pid)) = (hex4(&rest[p - 4..]), hex4(&rest[p + 5..])) {
                    return Some((vid, pid));
                }
            }
        }
    }
    None
}

/// One XInput pad as Windows sees it.
#[derive(Debug, Clone, Default)]
pub struct Pad {
    /// The top node of the pad (the first one of its device container).
    pub root: Node,
    /// The root and everything below it.
    pub tree: Vec<Node>,
    /// The chain above the root, nearest first.
    pub ancestors: Vec<Node>,
    /// Nodes that expose the XInput interface or are XInput-compatible HID nodes.
    pub seeds: Vec<String>,
    pub is_virtual: bool,
}

impl Pad {
    /// The instance paths HidHide must hide for this pad to disappear from games.
    pub fn hide_list(&self) -> Vec<String> {
        self.tree.iter().filter(|n| is_filterable_class(&n.class_guid) && !n.id.is_empty()).map(|n| n.id.clone()).collect()
    }

    /// Every vendor/product id found in the pad's nodes.
    pub fn ids(&self) -> Vec<(u16, u16)> {
        let mut out: Vec<(u16, u16)> = Vec::new();
        for n in &self.tree {
            if let Some(x) = extract_ids(&n.id) {
                if !out.contains(&x) {
                    out.push(x);
                }
            }
        }
        out
    }

    /// A name for the user: the XInput-compatible HID node's ("Xbox One Wireless Controller") rather than the
    /// first node's, which may be a hub, a wireless adapter or a generic "USB Input Device".
    pub fn name(&self) -> String {
        let named = |n: &&Node| !n.desc.is_empty() && !n.desc.eq_ignore_ascii_case("USB Input Device");
        let seed = self.tree.iter().filter(named).find(|n| n.id.to_ascii_uppercase().starts_with("HID\\") && self.seeds.iter().any(|s| s.eq_ignore_ascii_case(&n.id)));
        let best = seed.or_else(|| self.tree.iter().filter(named).find(|n| is_filterable_class(&n.class_guid))).or_else(|| self.tree.iter().find(named));
        best.map(|n| n.desc.clone()).unwrap_or_else(|| self.root.id.clone())
    }
}

/// The top node of the device a node belongs to: climb while the parent is in the same (non-system) container.
fn container_root(dn: u32) -> u32 {
    let own = prop_guid(dn, &DEVPKEY_Device_ContainerId);
    if own.is_empty() || own.eq_ignore_ascii_case(SYSTEM_CONTAINER) || own == NULL_GUID {
        return dn;
    }
    let mut cur = dn;
    for _ in 0..16 {
        match parent(cur) {
            Some(p) if prop_guid(p, &DEVPKEY_Device_ContainerId).eq_ignore_ascii_case(&own) => cur = p,
            _ => break,
        }
    }
    cur
}

/// Every XInput pad present, real and virtual.
pub fn xinput_pads() -> Vec<Pad> {
    let mut seeds = xusb_nodes();
    for id in ig_hid_nodes() {
        if !seeds.iter().any(|x| x.eq_ignore_ascii_case(&id)) {
            seeds.push(id);
        }
    }
    let mut pads: Vec<Pad> = Vec::new();
    for seed in seeds {
        let Some(dn) = locate(&seed) else { continue };
        let root_dn = container_root(dn);
        let root = node_of(root_dn);
        if let Some(p) = pads.iter_mut().find(|p| p.root.id.eq_ignore_ascii_case(&root.id)) {
            p.seeds.push(seed);
            continue;
        }
        // a seed that sits inside the tree of a pad already found belongs to that pad
        if let Some(p) = pads.iter_mut().find(|p| p.tree.iter().any(|n| n.id.eq_ignore_ascii_case(&seed))) {
            p.seeds.push(seed);
            continue;
        }
        let mut tree = Vec::new();
        subtree(root_dn, 0, &mut tree);
        let mut ancestors = Vec::new();
        let mut cur = root_dn;
        for _ in 0..24 {
            match parent(cur) {
                Some(p) => {
                    ancestors.push(node_of(p));
                    cur = p;
                }
                None => break,
            }
        }
        let is_virtual = is_virtual_ancestor(&root.id, &root.service) || ancestors.iter().any(|a| is_virtual_ancestor(&a.id, &a.service));
        // a pad found from one of its inner nodes: drop pads that are in fact inside this one
        pads.retain(|p| !tree.iter().any(|n| n.id.eq_ignore_ascii_case(&p.root.id)));
        pads.push(Pad { root, tree, ancestors, seeds: vec![seed], is_virtual });
    }
    pads
}

/// The nodes to hide so that games no longer see the real pad(s). When the real pad's vendor/product id is
/// known and several real pads are plugged in, only the matching ones are hidden.
pub fn hide_plan(pads: &[Pad], source: Option<(u16, u16)>) -> Vec<String> {
    let real: Vec<&Pad> = pads.iter().filter(|p| !p.is_virtual).collect();
    let matching: Vec<&Pad> = match source {
        Some(ids) if real.len() > 1 => real.iter().copied().filter(|p| p.ids().contains(&ids)).collect(),
        _ => Vec::new(),
    };
    let chosen = if matching.is_empty() { real } else { matching };
    let mut out: Vec<String> = Vec::new();
    for p in chosen {
        for id in p.hide_list() {
            if !out.iter().any(|x| x.eq_ignore_ascii_case(&id)) {
                out.push(id);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, class_guid: &str, service: &str) -> Node {
        Node { id: id.into(), class_guid: class_guid.into(), service: service.into(), started: true, ..Node::default() }
    }

    fn xbox_one() -> Pad {
        let root = node(r"USB\VID_045E&PID_02EA\3032363030303937", CLASS_XBOX_COMPOSITE, "xboxgip");
        Pad {
            tree: vec![
                root.clone(),
                node(r"USB\VID_045E&PID_02FF&IG_00\3032363030303937", CLASS_XNA_COMPOSITE, "xinputhid"),
                node(r"HID\VID_045E&PID_02FF&IG_00\9&3A7C&0&0000", CLASS_HID, ""),
                node(r"SWD\MMDEVAPI\{0.0.0.00000000}.{1234}", "{c166523c-fe0c-4a94-a586-f1a80cfbbf3e}", ""),
            ],
            ancestors: vec![node(r"USB\ROOT_HUB30\4&1&0&0", "", "USBHUB3"), node(r"PCI\VEN_8086&DEV_A36D", "", "USBXHCI"), node(r"ROOT\ACPI_HAL\0000", "", "")],
            root,
            seeds: vec![],
            is_virtual: false,
        }
    }

    fn vigem() -> Pad {
        let root = node(r"USB\VID_045E&PID_028E\01&2C3F4A1B&0&01", CLASS_XNA_COMPOSITE, "xusb22");
        Pad {
            tree: vec![root.clone(), node(r"HID\VID_045E&PID_028E&IG_00\2&1&0&0000", CLASS_HID, "")],
            ancestors: vec![node(r"ROOT\SYSTEM\0001", "", "ViGEmBus")],
            root,
            seeds: vec![],
            is_virtual: true,
        }
    }

    #[test]
    fn virtual_ancestors() {
        assert!(is_virtual_ancestor(r"ROOT\SYSTEM\0001", "ViGEmBus"));
        assert!(is_virtual_ancestor(r"ROOT\SYSTEM\0001", ""));
        assert!(is_virtual_ancestor(r"ROOT\VID_045E&PID_028E&IG_00\0000", "HIDMaestro"));
        assert!(is_virtual_ancestor(r"SWD\HIDMAESTRO\1", ""));
        assert!(!is_virtual_ancestor(r"ROOT\ACPI_HAL\0000", ""));
        assert!(!is_virtual_ancestor(r"USB\ROOT_HUB30\4&1&0&0", "USBHUB3"));
        assert!(!is_virtual_ancestor(r"HTREE\ROOT\0", ""));
        assert!(!is_virtual_ancestor(r"BTHENUM\{00001124-0000-1000-8000-00805F9B34FB}_VID&0002045E_PID&0B13\8&1", ""));
    }

    #[test]
    fn ids_from_instance_paths() {
        assert_eq!(extract_ids(r"USB\VID_045E&PID_02EA\3032"), Some((0x045E, 0x02EA)));
        assert_eq!(extract_ids(r"hid\vid_2e95&pid_7725&ig_00\8&1"), Some((0x2E95, 0x7725)));
        assert_eq!(extract_ids(r"BTHENUM\{00001124-0000-1000-8000-00805F9B34FB}_VID&0002045E_PID&0B13\8&1"), Some((0x045E, 0x0B13)));
        assert_eq!(extract_ids(r"ROOT\SYSTEM\0001"), None);
        assert_eq!(extract_ids("VID_12"), None);
    }

    #[test]
    fn hide_list_keeps_only_the_classes_hidhide_filters() {
        let p = xbox_one();
        assert_eq!(
            p.hide_list(),
            vec![r"USB\VID_045E&PID_02EA\3032363030303937", r"USB\VID_045E&PID_02FF&IG_00\3032363030303937", r"HID\VID_045E&PID_02FF&IG_00\9&3A7C&0&0000"]
        );
        assert!(p.ids().contains(&(0x045E, 0x02EA)));
    }

    #[test]
    fn the_virtual_pad_is_never_hidden() {
        let pads = vec![vigem(), xbox_one()];
        let plan = hide_plan(&pads, None);
        assert_eq!(plan.len(), 3);
        assert!(plan.iter().all(|id| !id.contains("028E")));
        assert!(hide_plan(&[vigem()], Some((0x045E, 0x028E))).is_empty());
    }

    #[test]
    fn with_two_real_pads_only_the_source_is_hidden_when_it_can_be_told_apart() {
        let mut other = xbox_one();
        other.root.id = r"USB\VID_2E95&PID_7725\AAA".into();
        other.tree = vec![node(r"USB\VID_2E95&PID_7725\AAA", CLASS_XNA_COMPOSITE, "xusb22"), node(r"HID\VID_2E95&PID_7725&IG_00\1", CLASS_HID, "")];
        let pads = vec![xbox_one(), other, vigem()];
        let plan = hide_plan(&pads, Some((0x2E95, 0x7725)));
        assert_eq!(plan, vec![r"USB\VID_2E95&PID_7725\AAA", r"HID\VID_2E95&PID_7725&IG_00\1"]);
        // unknown source: every real pad is hidden
        assert_eq!(hide_plan(&pads, None).len(), 5);
        assert_eq!(hide_plan(&pads, Some((0x1234, 0x5678))).len(), 5);
    }

    #[test]
    fn enumeration_runs_on_this_machine() {
        // no assumption on what is plugged in: it must simply work, and give every pad a root and a tree
        for p in xinput_pads() {
            assert!(!p.root.id.is_empty());
            assert!(p.tree.iter().any(|n| n.id == p.root.id));
            assert!(!p.seeds.is_empty());
            // a pad that reaches the machine's own root through real buses only is a real pad
            if !p.ancestors.iter().any(|a| is_virtual_ancestor(&a.id, &a.service)) && !is_virtual_ancestor(&p.root.id, &p.root.service) {
                assert!(!p.is_virtual);
            }
        }
    }
}
