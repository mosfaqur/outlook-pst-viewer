pub mod eml;
pub mod rtf;
pub mod zip_bundle;

use crate::config::format_size;
use outlook_pst::ltp::prop_context::PropertyValue;
use outlook_pst::messaging::attachment::{
    AnsiAttachment, Attachment, AttachmentData, UnicodeAttachment,
};
use outlook_pst::messaging::folder::Folder;
use outlook_pst::messaging::message::{AnsiMessage, Message, UnicodeMessage};
use outlook_pst::messaging::store::{AnsiStore, EntryId, Store, UnicodeStore};
use outlook_pst::ndb::block_ref::BlockRef;
use outlook_pst::ndb::byte_index::ByteIndex;
use outlook_pst::ndb::header::Header;
use outlook_pst::ndb::node_id::{NodeId, NID_ROOT_FOLDER};
use outlook_pst::ndb::root::Root;
use outlook_pst::{AnsiPstFile, PstFile, UnicodePstFile};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Sender, SyncSender};
use std::thread;

// MAPI property tags
const PR_MESSAGE_CLASS: u16 = 0x001A;
const PR_SUBJECT: u16 = 0x0037;
const PR_CLIENT_SUBMIT_TIME: u16 = 0x0039;
const PR_SENT_REPRESENTING_NAME: u16 = 0x0042;
const PR_TRANSPORT_MESSAGE_HEADERS: u16 = 0x007D;
const PR_SENDER_NAME: u16 = 0x0C1A;
const PR_SENDER_EMAIL_ADDRESS: u16 = 0x0C1F;
const PR_RECIPIENT_TYPE: u16 = 0x0C15;
const PR_DISPLAY_CC: u16 = 0x0E03;
const PR_DISPLAY_TO: u16 = 0x0E04;
const PR_MESSAGE_DELIVERY_TIME: u16 = 0x0E06;
const PR_BODY: u16 = 0x1000;
const PR_RTF_COMPRESSED: u16 = 0x1009;
const PR_BODY_HTML: u16 = 0x1013;
const PR_DISPLAY_NAME: u16 = 0x3001;
const PR_EMAIL_ADDRESS: u16 = 0x3003;
const PR_CREATION_TIME: u16 = 0x3007;
const PR_CONTAINER_CLASS: u16 = 0x3613;
const PR_ATTACH_FILENAME: u16 = 0x3704;
const PR_ATTACH_LONG_FILENAME: u16 = 0x3707;
const PR_ATTACH_MIME_TAG: u16 = 0x370E;
const PR_ATTACH_CONTENT_ID: u16 = 0x3712;
const PR_SMTP_ADDRESS: u16 = 0x39FE;
const PR_CONTACT_BUSINESS_PHONE: u16 = 0x3A08;
const PR_CONTACT_HOME_PHONE: u16 = 0x3A09;
const PR_CONTACT_COMPANY_NAME: u16 = 0x3A16;
const PR_CONTACT_JOB_TITLE: u16 = 0x3A17;
const PR_CONTACT_DEPARTMENT: u16 = 0x3A18;
const PR_CONTACT_MOBILE_PHONE: u16 = 0x3A1C;
const PR_INTERNET_CPID: u16 = 0x3FDE;
const PR_MESSAGE_CODEPAGE: u16 = 0x3FFD;
const PR_SENDER_SMTP_ADDRESS: u16 = 0x5D01;
const PR_SENT_REPRESENTING_SMTP_ADDRESS: u16 = 0x5D02;
const PR_SENDER_SMTP_ALT1: u16 = 0x5D0A;
const PR_SENDER_SMTP_ALT2: u16 = 0x5D0B;
const PR_ADDR_ALT: u16 = 0x3FFA;
const PR_LOCATION: u16 = 0x8016;
const PR_RECURRENCE_PATTERN: u16 = 0x8017;
const PR_TIMEZONE_STRING: u16 = 0x801F;
const PR_ONLINE_MEETING_LOCATION: u16 = 0x8085;

#[derive(Clone, Debug, Serialize)]
pub struct FolderNode {
    pub name: String,
    pub path: String,
    #[serde(rename = "type")]
    pub folder_type: String,
    pub message_count: i64,
    pub subfolder_count: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pst_path: Option<String>,
    pub children: Vec<FolderNode>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MessageSummary {
    pub msg_index: i64,
    pub folder_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pst_path: Option<String>,
    pub subject: String,
    pub sender_name: String,
    pub sender_email: String,
    pub to_display: String,
    pub cc_display: String,
    pub date_str: String,
    pub timestamp: i64,
    pub has_attachments: bool,
    pub num_attachments: i64,
    pub snippet: String,
    pub is_read: bool,
    pub is_flagged: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct RecipientInfo {
    pub name: String,
    pub email: String,
    #[serde(rename = "type")]
    pub r_type: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AttachmentInfo {
    pub att_index: i64,
    pub identifier: i64,
    pub filename: String,
    pub size: u64,
    pub formatted_size: String,
    pub mime: String,
    pub cid: Option<String>,
    pub extension: String,
    pub is_image: bool,
    pub is_pdf: bool,
    pub is_inline: bool,
    pub download_url: String,
    pub preview_url: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AppointmentInfo {
    pub location: String,
    pub recurrence: String,
    pub timezone: String,
    pub start_time: String,
    pub end_time: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ContactInfo {
    pub display_name: String,
    pub company: String,
    pub job_title: String,
    pub department: String,
    pub business_phone: String,
    pub home_phone: String,
    pub mobile_phone: String,
    pub email: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct MessageDetail {
    #[serde(flatten)]
    pub summary: MessageSummary,
    pub recipients: Vec<RecipientInfo>,
    pub transport_headers: String,
    pub attachments: Vec<AttachmentInfo>,
    pub body_html: String,
    pub body_text: String,
    pub body_type: String,
    pub appointment: Option<AppointmentInfo>,
    pub contact: Option<ContactInfo>,
    pub raw_properties: BTreeMap<String, String>,
}

pub struct IndexedMessageItem {
    pub summary: MessageSummary,
    pub attachments: Vec<AttachmentInfo>,
}

pub enum IndexStreamEvent {
    FolderTree(Vec<FolderNode>),
    FolderStart { folder_name: String },
    Message(IndexedMessageItem),
    FolderDone,
    Finished,
    Error(String),
}

enum PstCmd {
    GetFolderTree(Sender<Result<Vec<FolderNode>, String>>),
    GetFolderSummaries {
        folder_path: String,
        offset: usize,
        limit: usize,
        tx: Sender<Result<(Vec<MessageSummary>, usize), String>>,
    },
    GetMessageDetail {
        folder_path: String,
        msg_index: usize,
        public_folder_path: String,
        public_msg_index: i64,
        db_path: Option<PathBuf>,
        tx: Sender<Result<Option<MessageDetail>, String>>,
    },
    GetAttachmentData {
        folder_path: String,
        msg_index: usize,
        att_index: usize,
        tx: Sender<Result<Option<(Vec<u8>, String, String)>, String>>,
    },
    ExportEml {
        folder_path: String,
        msg_index: usize,
        db_path: Option<PathBuf>,
        tx: Sender<Result<Option<Vec<u8>>, String>>,
    },
    GetAllAttachmentsZip {
        folder_path: String,
        msg_index: usize,
        tx: Sender<Result<Option<Vec<u8>>, String>>,
    },
    StreamIndex {
        tx: SyncSender<IndexStreamEvent>,
    },
    Ping(Sender<bool>),
}

#[derive(Clone)]
pub struct PstHandle {
    pub pst_path: String,
    tx: Sender<PstCmd>,
}

impl PstHandle {
    pub fn open(path: &Path) -> Result<Self, String> {
        let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let pst_path = canon.to_string_lossy().into_owned();
        let pst_path_worker = pst_path.clone();
        let path_clone = canon.clone();

        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();
        let (cmd_tx, cmd_rx) = mpsc::channel::<PstCmd>();

        thread::Builder::new()
            .name(format!(
                "pst-actor-{}",
                canon
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("pst")
            ))
            .spawn(move || {
                let backend = match open_backend(&path_clone) {
                    Ok(b) => {
                        let _ = init_tx.send(Ok(()));
                        b
                    }
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                };
                let mut actor = PstActor::new(backend, pst_path_worker);
                while let Ok(cmd) = cmd_rx.recv() {
                    actor.handle(cmd);
                }
            })
            .map_err(|e| format!("Failed to spawn PST thread: {e}"))?;

        match init_rx.recv() {
            Ok(Ok(())) => Ok(Self { pst_path, tx: cmd_tx }),
            Ok(Err(e)) => Err(e),
            Err(e) => Err(format!("PST worker failed during startup: {e}")),
        }
    }

    pub fn is_alive(&self) -> bool {
        let (tx, rx) = mpsc::channel();
        if self.tx.send(PstCmd::Ping(tx)).is_err() {
            return false;
        }
        rx.recv().unwrap_or(false)
    }

    pub fn get_folder_tree(&self) -> Result<Vec<FolderNode>, String> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(PstCmd::GetFolderTree(tx))
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    pub fn get_folder_summaries(
        &self,
        folder_path: &str,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<MessageSummary>, usize), String> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(PstCmd::GetFolderSummaries {
                folder_path: folder_path.to_string(),
                offset,
                limit,
                tx,
            })
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    pub fn get_message_detail(
        &self,
        folder_path: &str,
        msg_index: usize,
        public_folder_path: &str,
        public_msg_index: i64,
        db_path: Option<&Path>,
    ) -> Result<Option<MessageDetail>, String> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(PstCmd::GetMessageDetail {
                folder_path: folder_path.to_string(),
                msg_index,
                public_folder_path: public_folder_path.to_string(),
                public_msg_index,
                db_path: db_path.map(|p| p.to_path_buf()),
                tx,
            })
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    pub fn get_attachment_data(
        &self,
        folder_path: &str,
        msg_index: usize,
        att_index: usize,
    ) -> Result<Option<(Vec<u8>, String, String)>, String> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(PstCmd::GetAttachmentData {
                folder_path: folder_path.to_string(),
                msg_index,
                att_index,
                tx,
            })
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    pub fn export_eml(
        &self,
        folder_path: &str,
        msg_index: usize,
        db_path: Option<&Path>,
    ) -> Result<Option<Vec<u8>>, String> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(PstCmd::ExportEml {
                folder_path: folder_path.to_string(),
                msg_index,
                db_path: db_path.map(|p| p.to_path_buf()),
                tx,
            })
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    pub fn get_all_attachments_zip(
        &self,
        folder_path: &str,
        msg_index: usize,
    ) -> Result<Option<Vec<u8>>, String> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(PstCmd::GetAllAttachmentsZip {
                folder_path: folder_path.to_string(),
                msg_index,
                tx,
            })
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    pub fn stream_index(&self, tx: SyncSender<IndexStreamEvent>) -> Result<(), String> {
        self.tx
            .send(PstCmd::StreamIndex { tx })
            .map_err(|e| e.to_string())
    }
}

enum Backend {
    Unicode(Rc<UnicodeStore>),
    Ansi(Rc<AnsiStore>),
}

impl Backend {
    fn store(&self) -> Rc<dyn Store> {
        match self {
            Backend::Unicode(s) => s.clone(),
            Backend::Ansi(s) => s.clone(),
        }
    }

    fn open_message(&self, eid: &EntryId) -> Result<Rc<dyn Message>, String> {
        match self {
            Backend::Unicode(s) => UnicodeMessage::read(s.clone(), eid, None)
                .map(|m| m as Rc<dyn Message>)
                .map_err(|e| e.to_string()),
            Backend::Ansi(s) => AnsiMessage::read(s.clone(), eid, None)
                .map(|m| m as Rc<dyn Message>)
                .map_err(|e| e.to_string()),
        }
    }

    fn open_attachments(&self, eid: &EntryId) -> Result<Vec<(NodeId, Rc<dyn Attachment>)>, String> {
        match self {
            Backend::Unicode(s) => {
                let msg = UnicodeMessage::read(s.clone(), eid, None).map_err(|e| e.to_string())?;
                let mut out = Vec::new();
                if let Some(at) = msg.attachment_table() {
                    for row in at.rows_matrix() {
                        let nid = NodeId::from(u32::from(row.id()));
                        if let Ok(att) = UnicodeAttachment::read(msg.clone(), nid, None) {
                            out.push((nid, att as Rc<dyn Attachment>));
                        }
                    }
                }
                Ok(out)
            }
            Backend::Ansi(s) => {
                let msg = AnsiMessage::read(s.clone(), eid, None).map_err(|e| e.to_string())?;
                let mut out = Vec::new();
                if let Some(at) = msg.attachment_table() {
                    for row in at.rows_matrix() {
                        let nid = NodeId::from(u32::from(row.id()));
                        if let Ok(att) = AnsiAttachment::read(msg.clone(), nid, None) {
                            out.push((nid, att as Rc<dyn Attachment>));
                        }
                    }
                }
                Ok(out)
            }
        }
    }
}

fn inspect_unicode_failure_context(path: &Path, header_summary: &str) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else {
        return header_summary.to_string();
    };
    let mut head = [0u8; 32];
    let head_hex = if f.read_exact(&mut head).is_ok() {
        format!(
            "wMagicClient={:02x}{:02x} wVer={} wVerClient={}",
            head[8],
            head[9],
            u16::from_le_bytes([head[10], head[11]]),
            u16::from_le_bytes([head[12], head[13]])
        )
    } else {
        String::new()
    };
    let mut extra = String::new();
    if let Some(off_str) = header_summary.split("nbt=0x").nth(1).and_then(|s| s.split(' ').next()) {
        if let Ok(off) = u64::from_str_radix(off_str, 16) {
            let mut buf = vec![0u8; 4096];
            if f.seek(SeekFrom::Start(off)).is_ok() {
                let n = f.read(&mut buf).unwrap_or(0);
                if n >= 512 {
                    let tail512: String = buf[488..512].iter().map(|b| format!("{b:02x}")).collect();
                    extra.push_str(&format!(" nbt[488..512]={tail512}"));
                }
                if n >= 4096 {
                    let tail4k: String = buf[4056..4096].iter().map(|b| format!("{b:02x}")).collect();
                    extra.push_str(&format!(" nbt[4056..4096]={tail4k}"));
                }
            }
        }
    }
    format!("{header_summary} {head_hex}{extra}")
}

fn open_backend(path: &Path) -> Result<Backend, String> {
    if let Err(e) = std::fs::File::open(path) {
        #[cfg(target_os = "windows")]
        if matches!(e.raw_os_error(), Some(32) | Some(33)) {
            return Err(format!(
                "The file is locked by another program (such as Microsoft Outlook). Close Outlook or open a copy of the file. ({e})"
            ));
        }
        return Err(format!("Cannot open file '{}': {e}", path.display()));
    }

    match UnicodePstFile::open(path) {
        Ok(pst) => {
            let hdr = pst.header();
            let root = hdr.root();
            let summary = format!(
                "ver={:?} crypt={:?} amap={:?} eof=0x{:x} nbt=0x{:x} bbt=0x{:x}",
                hdr.version(),
                hdr.crypt_method(),
                root.amap_is_valid(),
                root.file_eof_index().index(),
                root.node_btree().index().index(),
                root.block_btree().index().index(),
            );
            let store = UnicodeStore::read(Rc::new(pst)).map_err(|e| {
                let ctx = inspect_unicode_failure_context(path, &summary);
                format!("Failed to read Unicode PST store: {e} [{ctx}]")
            })?;
            Ok(Backend::Unicode(store))
        }
        Err(unicode_err) => match AnsiPstFile::open(path) {
            Ok(pst) => {
                let store = AnsiStore::read(Rc::new(pst))
                    .map_err(|e| format!("Failed to read ANSI PST store: {e}"))?;
                Ok(Backend::Ansi(store))
            }
            Err(ansi_err) => Err(format!(
                "Unrecognized or unsupported PST/OST header (unicode: {unicode_err}; ansi: {ansi_err})"
            )),
        },
    }
}

struct PstActor {
    pst_path: String,
    backend: Backend,
    folder_eids: HashMap<String, EntryId>,
    folder_nids: HashMap<String, Vec<NodeId>>,
    folder_tree_cache: Option<Vec<FolderNode>>,
    email_cache: HashMap<String, String>,
}

impl PstActor {
    fn new(backend: Backend, pst_path: String) -> Self {
        let mut actor = Self {
            pst_path,
            backend,
            folder_eids: HashMap::new(),
            folder_nids: HashMap::new(),
            folder_tree_cache: None,
            email_cache: HashMap::new(),
        };
        let _ = actor.ensure_folder_tree();
        actor
    }

    fn handle(&mut self, cmd: PstCmd) {
        match cmd {
            PstCmd::Ping(tx) => {
                let _ = tx.send(true);
            }
            PstCmd::GetFolderTree(tx) => {
                let _ = tx.send(self.ensure_folder_tree());
            }
            PstCmd::GetFolderSummaries {
                folder_path,
                offset,
                limit,
                tx,
            } => {
                let _ = tx.send(self.get_folder_summaries(&folder_path, offset, limit));
            }
            PstCmd::GetMessageDetail {
                folder_path,
                msg_index,
                public_folder_path,
                public_msg_index,
                db_path,
                tx,
            } => {
                let _ = tx.send(self.get_message_detail(
                    &folder_path,
                    msg_index,
                    &public_folder_path,
                    public_msg_index,
                    db_path.as_deref(),
                ));
            }
            PstCmd::GetAttachmentData {
                folder_path,
                msg_index,
                att_index,
                tx,
            } => {
                let _ = tx.send(self.get_attachment_data(&folder_path, msg_index, att_index));
            }
            PstCmd::ExportEml {
                folder_path,
                msg_index,
                db_path,
                tx,
            } => {
                let _ = tx.send(self.export_eml(&folder_path, msg_index, db_path.as_deref()));
            }
            PstCmd::GetAllAttachmentsZip {
                folder_path,
                msg_index,
                tx,
            } => {
                let _ = tx.send(self.get_all_attachments_zip(&folder_path, msg_index));
            }
            PstCmd::StreamIndex { tx } => {
                self.stream_index(tx);
            }
        }
    }

    fn ensure_folder_tree(&mut self) -> Result<Vec<FolderNode>, String> {
        if let Some(ref tree) = self.folder_tree_cache {
            return Ok(tree.clone());
        }
        let store = self.backend.store();
        let root_eid = store
            .properties()
            .make_entry_id(NID_ROOT_FOLDER)
            .map_err(|e| e.to_string())?;
        let root_folder = store.open_folder(&root_eid).map_err(|e| e.to_string())?;

        let mut tree = Vec::new();
        if let Some(ht) = root_folder.hierarchy_table() {
            for row in ht.rows_matrix() {
                let nid = NodeId::from(u32::from(row.id()));
                if let Ok(eid) = store.properties().make_entry_id(nid) {
                    if let Ok(sub) = store.open_folder(&eid) {
                        if let Some(node) = self.build_folder_node(&store, &sub, &eid, "") {
                            tree.push(node);
                        }
                    }
                }
            }
        }

        self.folder_tree_cache = Some(tree.clone());
        Ok(tree)
    }

    fn build_folder_node(
        &mut self,
        store: &Rc<dyn Store>,
        folder: &Rc<dyn Folder>,
        eid: &EntryId,
        parent_path: &str,
    ) -> Option<FolderNode> {
        let props = folder.properties();
        // Skip Search Folders (0x3601 == 2) / "Search Root" to match pypff non-virtual tree
        let folder_type_num = match props.get(0x3601) {
            Some(PropertyValue::Integer32(v)) => *v,
            _ => 1,
        };
        let name = props
            .display_name()
            .unwrap_or_else(|_| "Root".to_string())
            .trim()
            .to_string();
        let name = if name.is_empty() {
            "Root".to_string()
        } else {
            name
        };

        if folder_type_num == 2 || name.eq_ignore_ascii_case("Search Root") {
            return None;
        }

        let path = if parent_path.is_empty() {
            name.clone()
        } else {
            format!("{parent_path}/{name}")
        };

        self.folder_eids.insert(path.clone(), *eid);

        let container_class = match props.get(PR_CONTAINER_CLASS) {
            Some(PropertyValue::Unicode(u)) => u.to_string(),
            Some(PropertyValue::String8(s)) => String::from_utf8_lossy(s.buffer()).into_owned(),
            _ => String::new(),
        };
        let folder_type = detect_folder_type(&name, &container_class);
        let msg_count = props.content_count().unwrap_or(0) as i64;

        let mut children = Vec::new();
        if let Some(ht) = folder.hierarchy_table() {
            for row in ht.rows_matrix() {
                let nid = NodeId::from(u32::from(row.id()));
                if let Ok(sub_eid) = store.properties().make_entry_id(nid) {
                    if let Ok(sub) = store.open_folder(&sub_eid) {
                        if let Some(child) = self.build_folder_node(store, &sub, &sub_eid, &path) {
                            children.push(child);
                        }
                    }
                }
            }
        }

        Some(FolderNode {
            name,
            path,
            folder_type,
            message_count: msg_count,
            subfolder_count: children.len() as i64,
            pst_path: Some(self.pst_path.clone()),
            children,
        })
    }

    fn resolve_folder_nids(&mut self, folder_path: &str) -> Result<Vec<NodeId>, String> {
        let key = self.normalize_folder_key(folder_path)?;
        if let Some(nids) = self.folder_nids.get(&key) {
            return Ok(nids.clone());
        }
        let eid = *self
            .folder_eids
            .get(&key)
            .ok_or_else(|| format!("Folder not found: {folder_path}"))?;
        let store = self.backend.store();
        let folder = store.open_folder(&eid).map_err(|e| e.to_string())?;
        let nids: Vec<NodeId> = match folder.contents_table() {
            Some(ct) => ct
                .rows_matrix()
                .map(|r| NodeId::from(u32::from(r.id())))
                .collect(),
            None => Vec::new(),
        };
        self.folder_nids.insert(key, nids.clone());
        Ok(nids)
    }

    fn normalize_folder_key(&mut self, folder_path: &str) -> Result<String, String> {
        self.ensure_folder_tree()?;
        if self.folder_eids.contains_key(folder_path) {
            return Ok(folder_path.to_string());
        }
        let trimmed = folder_path.trim_matches('/');
        for k in self.folder_eids.keys() {
            if k.trim_matches('/') == trimmed {
                return Ok(k.clone());
            }
        }
        Err(format!("Folder not found: {folder_path}"))
    }

    fn get_folder_summaries(
        &mut self,
        folder_path: &str,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<MessageSummary>, usize), String> {
        let nids = self.resolve_folder_nids(folder_path)?;
        let total = nids.len();
        let start = offset.min(total);
        let end = (start + limit).min(total);
        let store = self.backend.store();

        let mut list = Vec::with_capacity(end - start);
        for (i, nid) in nids[start..end].iter().enumerate() {
            let msg_index = start + i;
            let mut summary = match store
                .properties()
                .make_entry_id(*nid)
                .map_err(|e| e.to_string())
                .and_then(|eid| self.backend.open_message(&eid))
            {
                Ok(msg) => extract_message_summary(msg.as_ref(), folder_path, msg_index as i64),
                Err(_) => MessageSummary {
                    msg_index: msg_index as i64,
                    folder_path: folder_path.to_string(),
                    pst_path: Some(self.pst_path.clone()),
                    subject: format!("(Error loading message {msg_index})"),
                    sender_name: "Unknown".to_string(),
                    sender_email: String::new(),
                    to_display: String::new(),
                    cc_display: String::new(),
                    date_str: String::new(),
                    timestamp: 0,
                    has_attachments: false,
                    num_attachments: 0,
                    snippet: String::new(),
                    is_read: true,
                    is_flagged: false,
                },
            };
            summary.pst_path = Some(self.pst_path.clone());
            list.push(summary);
        }
        Ok((list, total))
    }

    fn get_message_detail(
        &mut self,
        folder_path: &str,
        msg_index: usize,
        public_folder_path: &str,
        public_msg_index: i64,
        db_path: Option<&Path>,
    ) -> Result<Option<MessageDetail>, String> {
        let nids = match self.resolve_folder_nids(folder_path) {
            Ok(v) => v,
            Err(_) => return Ok(None),
        };
        let Some(&nid) = nids.get(msg_index) else {
            return Ok(None);
        };
        let store = self.backend.store();
        let eid = store
            .properties()
            .make_entry_id(nid)
            .map_err(|e| e.to_string())?;
        let msg = match self.backend.open_message(&eid) {
            Ok(m) => m,
            Err(_) => return Ok(None),
        };

        let mut summary = extract_message_summary(msg.as_ref(), public_folder_path, public_msg_index);
        summary.pst_path = Some(self.pst_path.clone());
        let cpid = get_codepage(msg.as_ref());
        let transport_headers = prop_str(msg.properties().get(PR_TRANSPORT_MESSAGE_HEADERS), cpid);

        // 1. Parse recipients from transport headers first
        let mut recipients = if !transport_headers.is_empty() {
            parse_recipients_from_headers(&transport_headers)
        } else {
            Vec::new()
        };

        // 2. Fallback to MAPI recipient table
        if recipients.is_empty() {
            if let Some(rt) = msg.recipient_table() {
                let col_descs = rt.context().columns();
                for row in rt.rows_matrix() {
                    if let Ok(col_vals) = row.columns(rt.context()) {
                        let mut name = String::new();
                        let mut smtp_email = String::new();
                        let mut raw_email = String::new();
                        let mut rtype_val = 1i32;

                        for (desc, val_opt) in col_descs.iter().zip(col_vals.iter()) {
                            let Some(val) = val_opt else { continue };
                            let Ok(pv) = rt.read_column(val, desc.prop_type()) else {
                                continue;
                            };
                            match desc.prop_id() {
                                PR_DISPLAY_NAME => name = prop_str(Some(&pv), cpid),
                                PR_SMTP_ADDRESS => smtp_email = prop_str(Some(&pv), cpid),
                                PR_EMAIL_ADDRESS => raw_email = prop_str(Some(&pv), cpid),
                                PR_RECIPIENT_TYPE => {
                                    if let PropertyValue::Integer32(v) = pv {
                                        rtype_val = v;
                                    }
                                }
                                _ => {}
                            }
                        }

                        let email = if smtp_email.contains('@') {
                            smtp_email
                        } else if raw_email.contains('@') {
                            raw_email
                        } else {
                            String::new()
                        };
                        let r_type = match rtype_val {
                            2 => "cc",
                            3 => "bcc",
                            _ => "to",
                        }
                        .to_string();
                        if !name.is_empty() || !email.is_empty() {
                            recipients.push(RecipientInfo {
                                name: if name.is_empty() { email.clone() } else { name },
                                email,
                                r_type,
                            });
                        }
                    }
                }
            }
        }

        // 3. Fallback to display strings
        if recipients.is_empty() {
            for part in summary.to_display.split(';') {
                let p = part.trim();
                if !p.is_empty() {
                    let (n, e) = split_display_addr(p);
                    recipients.push(RecipientInfo {
                        name: if n.is_empty() { e.clone() } else { n },
                        email: e,
                        r_type: "to".to_string(),
                    });
                }
            }
            for part in summary.cc_display.split(';') {
                let p = part.trim();
                if !p.is_empty() {
                    let (n, e) = split_display_addr(p);
                    recipients.push(RecipientInfo {
                        name: if n.is_empty() { e.clone() } else { n },
                        email: e,
                        r_type: "cc".to_string(),
                    });
                }
            }
        }

        // Resolve missing SMTP addresses via SQLite directory
        for r in &mut recipients {
            if r.email.is_empty() && !r.name.is_empty() {
                let resolved = self.lookup_email_for_name(&r.name, db_path);
                if !resolved.is_empty() {
                    r.email = resolved;
                }
            }
        }
        if !summary.sender_email.contains('@') {
            let resolved = self.lookup_email_for_name(&summary.sender_name, db_path);
            if !resolved.is_empty() {
                summary.sender_email = resolved;
            }
        }

        // Attachments
        let mut attachments = Vec::new();
        if let Ok(att_list) = self.backend.open_attachments(&eid) {
            for (idx, (anid, att)) in att_list.iter().enumerate() {
                attachments.push(build_attachment_info(
                    att.as_ref(),
                    *anid,
                    cpid,
                    public_folder_path,
                    public_msg_index,
                    idx as i64,
                    Some(&self.pst_path),
                ));
            }
        }

        // Body extraction: HTML -> Compressed RTF -> Plain Text
        let (mut body_html, body_text, body_type) = extract_body(msg.as_ref(), cpid);
        if !body_html.is_empty() && !attachments.is_empty() {
            body_html = rewrite_inline_cids(
                &body_html,
                &attachments,
                public_folder_path,
                public_msg_index,
                Some(&self.pst_path),
            );
        }

        let appointment = extract_appointment_info(msg.as_ref(), cpid, &summary.date_str);
        let contact = extract_contact_info(msg.as_ref(), cpid);

        let mut raw_properties = BTreeMap::new();
        for (tag, val) in msg.properties().iter() {
            let s = prop_value_debug(val, cpid);
            if s.len() < 200 {
                raw_properties.insert(format!("0x{tag:04x}"), s);
            }
        }

        Ok(Some(MessageDetail {
            summary,
            recipients,
            transport_headers,
            attachments,
            body_html,
            body_text,
            body_type,
            appointment,
            contact,
            raw_properties,
        }))
    }

    fn get_attachment_data(
        &mut self,
        folder_path: &str,
        msg_index: usize,
        att_index: usize,
    ) -> Result<Option<(Vec<u8>, String, String)>, String> {
        let nids = match self.resolve_folder_nids(folder_path) {
            Ok(v) => v,
            Err(_) => return Ok(None),
        };
        let Some(&nid) = nids.get(msg_index) else {
            return Ok(None);
        };
        let store = self.backend.store();
        let eid = store
            .properties()
            .make_entry_id(nid)
            .map_err(|e| e.to_string())?;
        let msg = match self.backend.open_message(&eid) {
            Ok(m) => m,
            Err(_) => return Ok(None),
        };
        let cpid = get_codepage(msg.as_ref());
        let att_list = self.backend.open_attachments(&eid)?;
        let Some((anid, att)) = att_list.get(att_index) else {
            return Ok(None);
        };
        let info = build_attachment_info(
            att.as_ref(),
            *anid,
            cpid,
            folder_path,
            msg_index as i64,
            att_index as i64,
            Some(&self.pst_path),
        );
        let data = extract_attachment_bytes(att.as_ref(), &info.filename);
        let (fname, mime) = if matches!(att.data(), Some(AttachmentData::Message(_))) && !info.filename.to_ascii_lowercase().ends_with(".eml") {
            (format!("{}.eml", info.filename), "message/rfc822".to_string())
        } else {
            (info.filename, info.mime)
        };
        Ok(Some((data, fname, mime)))
    }

    fn export_eml(
        &mut self,
        folder_path: &str,
        msg_index: usize,
        db_path: Option<&Path>,
    ) -> Result<Option<Vec<u8>>, String> {
        let Some(detail) = self.get_message_detail(
            folder_path,
            msg_index,
            folder_path,
            msg_index as i64,
            db_path,
        )? else {
            return Ok(None);
        };

        let mut raw_atts: Vec<(String, String, Vec<u8>)> = Vec::new();
        for att in &detail.attachments {
            if let Ok(Some((data, fname, mime))) =
                self.get_attachment_data(folder_path, msg_index, att.att_index as usize)
            {
                raw_atts.push((fname, mime, data));
            }
        }
        let att_refs: Vec<eml::EmlAttachment<'_>> = raw_atts
            .iter()
            .map(|(f, m, d)| eml::EmlAttachment {
                filename: f,
                mime: m,
                data: d,
            })
            .collect();

        Ok(Some(eml::build_eml(
            &detail.summary.subject,
            &detail.summary.sender_name,
            &detail.summary.sender_email,
            &detail.summary.to_display,
            &detail.summary.cc_display,
            detail.summary.timestamp,
            &detail.body_text,
            &detail.body_html,
            &att_refs,
        )))
    }

    fn get_all_attachments_zip(
        &mut self,
        folder_path: &str,
        msg_index: usize,
    ) -> Result<Option<Vec<u8>>, String> {
        let nids = match self.resolve_folder_nids(folder_path) {
            Ok(v) => v,
            Err(_) => return Ok(None),
        };
        let Some(&nid) = nids.get(msg_index) else {
            return Ok(None);
        };
        let store = self.backend.store();
        let eid = store
            .properties()
            .make_entry_id(nid)
            .map_err(|e| e.to_string())?;
        let msg = match self.backend.open_message(&eid) {
            Ok(m) => m,
            Err(_) => return Ok(None),
        };
        let cpid = get_codepage(msg.as_ref());
        let att_list = self.backend.open_attachments(&eid)?;
        if att_list.is_empty() {
            return Ok(None);
        }
        let mut items = Vec::with_capacity(att_list.len());
        for (idx, (anid, att)) in att_list.iter().enumerate() {
            let info = build_attachment_info(
                att.as_ref(),
                *anid,
                cpid,
                folder_path,
                msg_index as i64,
                idx as i64,
                Some(&self.pst_path),
            );
            let data = extract_attachment_bytes(att.as_ref(), &info.filename);
            items.push((info.filename, data));
        }
        Ok(zip_bundle::build_attachments_zip(&items))
    }

    fn stream_index(&mut self, tx: SyncSender<IndexStreamEvent>) {
        let tree = match self.ensure_folder_tree() {
            Ok(t) => t,
            Err(e) => {
                let _ = tx.send(IndexStreamEvent::Error(e));
                return;
            }
        };
        if tx.send(IndexStreamEvent::FolderTree(tree.clone())).is_err() {
            return;
        }

        let mut flat = Vec::new();
        fn collect(nodes: &[FolderNode], out: &mut Vec<FolderNode>) {
            for n in nodes {
                out.push(n.clone());
                collect(&n.children, out);
            }
        }
        collect(&tree, &mut flat);

        let store = self.backend.store();
        for f in flat {
            let nids = match self.resolve_folder_nids(&f.path) {
                Ok(v) => v,
                Err(_) => continue,
            };
            if tx
                .send(IndexStreamEvent::FolderStart {
                    folder_name: f.name.clone(),
                })
                .is_err()
            {
                return;
            }

            for (i, nid) in nids.iter().enumerate() {
                let Ok(eid) = store.properties().make_entry_id(*nid) else {
                    continue;
                };
                let Ok(msg) = self.backend.open_message(&eid) else {
                    continue;
                };
                let summary = extract_message_summary(msg.as_ref(), &f.path, i as i64);
                let cpid = get_codepage(msg.as_ref());
                let mut attachments = Vec::new();
                if summary.num_attachments > 0 {
                    if let Ok(att_list) = self.backend.open_attachments(&eid) {
                        for (a_idx, (anid, att)) in att_list.iter().enumerate() {
                            attachments.push(build_attachment_info(
                                att.as_ref(),
                                *anid,
                                cpid,
                                &f.path,
                                i as i64,
                                a_idx as i64,
                                Some(&self.pst_path),
                            ));
                        }
                    }
                }
                if tx
                    .send(IndexStreamEvent::Message(IndexedMessageItem {
                        summary,
                        attachments,
                    }))
                    .is_err()
                {
                    return;
                }
            }
            if tx.send(IndexStreamEvent::FolderDone).is_err() {
                return;
            }
        }
        let _ = tx.send(IndexStreamEvent::Finished);
    }

    fn lookup_email_for_name(&mut self, name: &str, db_path: Option<&Path>) -> String {
        let clean = name.trim();
        if clean.is_empty() {
            return String::new();
        }
        if let Some(cached) = self.email_cache.get(clean) {
            return cached.clone();
        }
        let mut found = String::new();
        if let Some(p) = db_path {
            if p.exists() {
                if let Ok(conn) = Connection::open(p) {
                    let _ = conn.busy_timeout(std::time::Duration::from_secs(2));
                    if let Ok(em) = conn.query_row(
                        "SELECT sender_email FROM messages WHERE sender_name = ?1 AND sender_email LIKE '%@%' LIMIT 1",
                        [clean],
                        |r| r.get::<_, String>(0),
                    ) {
                        found = em;
                    }
                    if found.is_empty() {
                        let no_org = clean
                            .replace("(Nokia)", "")
                            .replace("(EXT-Nokia)", "")
                            .trim()
                            .to_string();
                        if no_org.len() >= 3 {
                            let pat = format!("%{no_org}%");
                            if let Ok(em) = conn.query_row(
                                "SELECT sender_email FROM messages WHERE sender_name LIKE ?1 AND sender_email LIKE '%@%' LIMIT 1",
                                [&pat],
                                |r| r.get::<_, String>(0),
                            ) {
                                found = em;
                            }
                            if found.is_empty() {
                                if let Ok(em) = conn.query_row(
                                    "SELECT sender_email FROM messages WHERE folder_path LIKE '%Contacts%' AND subject LIKE ?1 AND sender_email LIKE '%@%' LIMIT 1",
                                    [&pat],
                                    |r| r.get::<_, String>(0),
                                ) {
                                    found = em;
                                }
                            }
                        }
                    }
                }
            }
        }
        self.email_cache.insert(clean.to_string(), found.clone());
        found
    }
}

pub fn detect_folder_type(name: &str, container_class: &str) -> String {
    let cc = container_class.to_ascii_lowercase();
    if cc.contains("appointment") {
        return "calendar".to_string();
    } else if cc.contains("contact") {
        return "contacts".to_string();
    } else if cc.contains("task") {
        return "tasks".to_string();
    } else if cc.contains("stickynote") {
        return "notes".to_string();
    }
    let ln = name.to_ascii_lowercase();
    if ln.contains("inbox") {
        "inbox"
    } else if ln.contains("sent") {
        "sent"
    } else if ln.contains("draft") {
        "drafts"
    } else if ln.contains("delete") || ln.contains("trash") {
        "deleted"
    } else if ln.contains("junk") || ln.contains("spam") {
        "junk"
    } else if ln.contains("archive") {
        "archive"
    } else if ln.contains("calendar") {
        "calendar"
    } else if ln.contains("contact") || ln.contains("recipient") {
        "contacts"
    } else if ln.contains("task") {
        "tasks"
    } else if ln.contains("note") {
        "notes"
    } else if ln.contains("sync") {
        "sync"
    } else {
        "folder"
    }
    .to_string()
}

fn get_codepage(msg: &dyn Message) -> u32 {
    for tag in [PR_INTERNET_CPID, PR_MESSAGE_CODEPAGE] {
        if let Some(PropertyValue::Integer32(cp)) = msg.properties().get(tag) {
            if *cp > 0 {
                return *cp as u32;
            }
        }
    }
    1252
}

fn decode_bytes(bytes: &[u8], cpid: u32) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    // Strip trailing nul
    let trimmed = match bytes.iter().position(|&b| b == 0) {
        Some(pos) => &bytes[..pos],
        None => bytes,
    };
    if let Ok(s) = std::str::from_utf8(trimmed) {
        return s.to_string();
    }
    if let Some(enc) = codepage::to_encoding(cpid as u16) {
        let (cow, _, _) = enc.decode(trimmed);
        return cow.into_owned();
    }
    let (cow, _, _) = encoding_rs::WINDOWS_1252.decode(trimmed);
    cow.into_owned()
}

fn prop_str(val: Option<&PropertyValue>, cpid: u32) -> String {
    match val {
        Some(PropertyValue::Unicode(u)) => u.to_string().trim_end_matches('\0').to_string(),
        Some(PropertyValue::String8(s)) => decode_bytes(s.buffer(), cpid),
        _ => String::new(),
    }
}

fn prop_value_debug(val: &PropertyValue, cpid: u32) -> String {
    match val {
        PropertyValue::Unicode(u) => u.to_string(),
        PropertyValue::String8(s) => decode_bytes(s.buffer(), cpid),
        PropertyValue::Integer16(v) => v.to_string(),
        PropertyValue::Integer32(v) => v.to_string(),
        PropertyValue::Integer64(v) => v.to_string(),
        PropertyValue::Boolean(v) => v.to_string(),
        PropertyValue::Time(v) => v.to_string(),
        _ => format!("{val:?}"),
    }
}

fn clean_subject(raw: String) -> String {
    let mut chars = raw.chars();
    if chars.next() == Some('\x01') {
        if chars.next().is_some() {
            return chars.collect::<String>().trim().to_string();
        }
    }
    raw.trim().to_string()
}

fn filetime_to_unix_and_iso(ft: i64) -> (i64, String) {
    // FILETIME: 100ns intervals since 1601-01-01; Unix epoch offset = 11644473600 seconds
    if ft <= 0 {
        return (0, String::new());
    }
    let unix_secs = (ft / 10_000_000) - 11_644_473_600;
    if unix_secs <= 0 {
        return (0, String::new());
    }
    let iso = chrono::DateTime::from_timestamp(unix_secs, 0)
        .map(|dt| dt.format("%Y-%m-%dT%H:%M:%S+00:00").to_string())
        .unwrap_or_default();
    (unix_secs, iso)
}

fn extract_message_summary(msg: &dyn Message, folder_path: &str, msg_index: i64) -> MessageSummary {
    let props = msg.properties();
    let cpid = get_codepage(msg);

    let mut subject = clean_subject(prop_str(props.get(PR_SUBJECT), cpid));
    let mut sender_name = prop_str(props.get(PR_SENDER_NAME), cpid);
    if sender_name.is_empty() {
        sender_name = prop_str(props.get(PR_SENT_REPRESENTING_NAME), cpid);
    }
    let mut sender_email = prop_str(props.get(PR_SENDER_EMAIL_ADDRESS), cpid);
    if !sender_email.contains('@') {
        sender_email.clear();
    }
    if sender_email.is_empty() {
        for tag in [
            PR_SENDER_SMTP_ALT1,
            PR_SENDER_SMTP_ALT2,
            PR_ADDR_ALT,
            PR_SENDER_SMTP_ADDRESS,
            PR_SENT_REPRESENTING_SMTP_ADDRESS,
        ] {
            let candidate = prop_str(props.get(tag), cpid);
            if candidate.contains('@') {
                sender_email = candidate;
                break;
            }
        }
    }

    let mut to_display = prop_str(props.get(PR_DISPLAY_TO), cpid);
    let mut cc_display = prop_str(props.get(PR_DISPLAY_CC), cpid);

    let mut timestamp = 0i64;
    let mut date_str = String::new();
    for tag in [PR_MESSAGE_DELIVERY_TIME, PR_CLIENT_SUBMIT_TIME, PR_CREATION_TIME] {
        if let Some(PropertyValue::Time(ft)) = props.get(tag) {
            let (ts, iso) = filetime_to_unix_and_iso(*ft);
            if ts > 0 {
                timestamp = ts;
                date_str = iso;
                break;
            }
        }
    }

    let headers = prop_str(props.get(PR_TRANSPORT_MESSAGE_HEADERS), cpid);
    if !headers.is_empty() {
        let parsed = parse_headers_map(&headers);
        if let Some(from_val) = parsed.get("from") {
            let list = parse_address_list(from_val);
            if let Some((n, e)) = list.first() {
                if !n.is_empty() {
                    sender_name = n.clone();
                }
                if e.contains('@') {
                    sender_email = e.clone();
                }
            }
        }
        if let Some(to_val) = parsed.get("to") {
            let list = parse_address_list(to_val);
            if !list.is_empty() {
                to_display = list
                    .iter()
                    .map(|(n, e)| match (!n.is_empty(), !e.is_empty()) {
                        (true, true) => format!("{n} <{e}>"),
                        (false, true) => e.clone(),
                        _ => n.clone(),
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
            }
        }
        if let Some(cc_val) = parsed.get("cc") {
            let list = parse_address_list(cc_val);
            if !list.is_empty() {
                cc_display = list
                    .iter()
                    .map(|(n, e)| match (!n.is_empty(), !e.is_empty()) {
                        (true, true) => format!("{n} <{e}>"),
                        (false, true) => e.clone(),
                        _ => n.clone(),
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
            }
        }
        if timestamp == 0 {
            if let Some(date_val) = parsed.get("date") {
                if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(date_val.trim()) {
                    timestamp = dt.timestamp();
                    date_str = dt.to_rfc3339();
                }
            }
        }
    }

    let num_attachments = msg
        .attachment_table()
        .map(|t| t.rows_matrix().count() as i64)
        .unwrap_or(0);

    // Snippet: plain text -> HTML -> RTF
    let mut snippet = String::new();
    let plain = prop_str(props.get(PR_BODY), cpid);
    if !plain.trim().is_empty() {
        snippet = collapse_snippet(&plain);
    }
    if snippet.is_empty() {
        let html_str = prop_binary_or_str(props.get(PR_BODY_HTML), cpid);
        if !html_str.is_empty() {
            snippet = html_to_snippet(&html_str);
        }
    }
    if snippet.is_empty() {
        if let Some(PropertyValue::Binary(b)) = props.get(PR_RTF_COMPRESSED) {
            if let Some(decomp) = rtf::decompress_rtf(b.buffer()) {
                if let Some(h) = rtf::extract_html_from_rtf(&decomp) {
                    snippet = html_to_snippet(&h);
                } else {
                    snippet = collapse_snippet(&rtf::rtf_to_plain_text(&decomp));
                }
            }
        }
    }

    if subject.is_empty() {
        subject = "(No Subject)".to_string();
    }
    if sender_name.is_empty() {
        sender_name = "Unknown".to_string();
    }

    MessageSummary {
        msg_index,
        folder_path: folder_path.to_string(),
        pst_path: None,
        subject,
        sender_name,
        sender_email,
        to_display,
        cc_display,
        date_str,
        timestamp,
        has_attachments: num_attachments > 0,
        num_attachments,
        snippet,
        is_read: true,
        is_flagged: false,
    }
}

fn prop_binary_or_str(val: Option<&PropertyValue>, cpid: u32) -> String {
    match val {
        Some(PropertyValue::Binary(b)) => decode_bytes(b.buffer(), cpid),
        Some(PropertyValue::Unicode(u)) => u.to_string(),
        Some(PropertyValue::String8(s)) => decode_bytes(s.buffer(), cpid),
        _ => String::new(),
    }
}

fn extract_body(msg: &dyn Message, cpid: u32) -> (String, String, String) {
    let props = msg.properties();
    let mut body_html = prop_binary_or_str(props.get(PR_BODY_HTML), cpid);
    let mut body_text = String::new();
    let mut body_type = if !body_html.trim().is_empty() {
        "html".to_string()
    } else {
        "none".to_string()
    };

    if body_html.trim().is_empty() {
        body_html.clear();
        if let Some(PropertyValue::Binary(b)) = props.get(PR_RTF_COMPRESSED) {
            if let Some(decomp) = rtf::decompress_rtf(b.buffer()) {
                if let Some(extracted_html) = rtf::extract_html_from_rtf(&decomp) {
                    body_html = extracted_html;
                    body_type = "html".to_string();
                } else {
                    body_text = rtf::rtf_to_plain_text(&decomp);
                    if !body_text.is_empty() {
                        body_type = "rtf".to_string();
                    }
                }
            }
        }
    }

    if body_html.is_empty() && body_text.is_empty() {
        let plain = prop_str(props.get(PR_BODY), cpid);
        if !plain.is_empty() {
            body_text = plain;
            body_type = "text".to_string();
        }
    } else if body_text.is_empty() {
        let plain = prop_str(props.get(PR_BODY), cpid);
        if !plain.is_empty() {
            body_text = plain;
        }
    }

    if !body_text.is_empty() && body_html.is_empty() {
        let escaped = html_escape(&body_text);
        body_html = format!(
            "<div style='font-family: -apple-system, BlinkMacSystemFont, \"Segoe UI\", Roboto, sans-serif; font-size: 14px; line-height: 1.5; white-space: pre-wrap; word-wrap: break-word;'>{escaped}</div>"
        );
    }

    (body_html, body_text, body_type)
}

fn build_attachment_info(
    att: &dyn Attachment,
    anid: NodeId,
    cpid: u32,
    folder_path: &str,
    msg_index: i64,
    att_index: i64,
    pst_path: Option<&str>,
) -> AttachmentInfo {
    let props = att.properties();
    let mut filename = prop_str(props.get(PR_ATTACH_LONG_FILENAME), cpid);
    if filename.is_empty() {
        filename = prop_str(props.get(PR_ATTACH_FILENAME), cpid);
    }
    if filename.is_empty() {
        filename = prop_str(props.get(PR_DISPLAY_NAME), cpid);
    }
    if filename.is_empty() {
        filename = if matches!(att.data(), Some(AttachmentData::Message(_))) {
            format!("embedded_message_{}.eml", att_index + 1)
        } else {
            format!("attachment_{}", att_index + 1)
        };
    }

    let size = match att.data() {
        Some(AttachmentData::Binary(b)) => b.buffer().len() as u64,
        _ => props.attachment_size().unwrap_or(0).max(0) as u64,
    };

    let mut mime = prop_str(props.get(PR_ATTACH_MIME_TAG), cpid);
    let cid_raw = prop_str(props.get(PR_ATTACH_CONTENT_ID), cpid);
    let cid = if cid_raw.is_empty() { None } else { Some(cid_raw) };

    let extension = Path::new(&filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    if mime.is_empty() {
        mime = guess_mime(&extension).to_string();
    }

    let is_image = mime.starts_with("image/")
        || matches!(
            extension.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg"
        );
    let is_pdf = mime == "application/pdf" || extension == "pdf";
    let is_inline = cid.is_some();

    let encoded_folder = url_encode_component(folder_path);
    let pst_suffix = pst_path
        .filter(|s| !s.is_empty())
        .map(|s| format!("&pst_path={}", url_encode_component(s)))
        .unwrap_or_default();
    AttachmentInfo {
        att_index,
        identifier: u32::from(anid) as i64,
        filename,
        size,
        formatted_size: format_size(size),
        mime,
        cid,
        extension,
        is_image,
        is_pdf,
        is_inline,
        download_url: format!(
            "/api/attachment?folder_path={encoded_folder}&msg_index={msg_index}&att_index={att_index}{pst_suffix}"
        ),
        preview_url: format!(
            "/api/attachment?folder_path={encoded_folder}&msg_index={msg_index}&att_index={att_index}{pst_suffix}&inline=1"
        ),
    }
}

fn extract_attachment_bytes(att: &dyn Attachment, _filename: &str) -> Vec<u8> {
    match att.data() {
        Some(AttachmentData::Binary(b)) => b.buffer().to_vec(),
        Some(AttachmentData::Message(embedded_msg)) => {
            let cpid = get_codepage(embedded_msg.as_ref());
            let summary = extract_message_summary(embedded_msg.as_ref(), "", 0);
            let (body_html, body_text, _) = extract_body(embedded_msg.as_ref(), cpid);
            eml::build_eml(
                &summary.subject,
                &summary.sender_name,
                &summary.sender_email,
                &summary.to_display,
                &summary.cc_display,
                summary.timestamp,
                &body_text,
                &body_html,
                &[],
            )
        }
        None => Vec::new(),
    }
}

fn extract_appointment_info(
    msg: &dyn Message,
    cpid: u32,
    date_str: &str,
) -> Option<AppointmentInfo> {
    let props = msg.properties();
    let msg_class = prop_str(props.get(PR_MESSAGE_CLASS), cpid);
    if !msg_class.contains("IPM.Appointment") && !msg_class.contains("IPM.Schedule") {
        return None;
    }
    let mut location = prop_str(props.get(PR_LOCATION), cpid);
    if location.is_empty() {
        location = prop_str(props.get(PR_ONLINE_MEETING_LOCATION), cpid);
    }
    Some(AppointmentInfo {
        location,
        recurrence: prop_str(props.get(PR_RECURRENCE_PATTERN), cpid),
        timezone: prop_str(props.get(PR_TIMEZONE_STRING), cpid),
        start_time: date_str.to_string(),
        end_time: String::new(),
    })
}

fn extract_contact_info(msg: &dyn Message, cpid: u32) -> Option<ContactInfo> {
    let props = msg.properties();
    let msg_class = prop_str(props.get(PR_MESSAGE_CLASS), cpid);
    if !msg_class.contains("IPM.Contact") {
        return None;
    }
    let mut display_name = prop_str(props.get(PR_DISPLAY_NAME), cpid);
    if display_name.is_empty() {
        display_name = prop_str(props.get(0x3A06), cpid);
    }
    let mut mobile_phone = prop_str(props.get(PR_CONTACT_MOBILE_PHONE), cpid);
    if mobile_phone.is_empty() {
        mobile_phone = prop_str(props.get(PR_CONTACT_HOME_PHONE), cpid);
    }
    let mut email = prop_str(props.get(PR_SENDER_SMTP_ALT1), cpid);
    if email.is_empty() {
        email = prop_str(props.get(PR_SENDER_SMTP_ALT2), cpid);
    }
    if email.is_empty() {
        email = prop_str(props.get(PR_ADDR_ALT), cpid);
    }
    Some(ContactInfo {
        display_name,
        company: prop_str(props.get(PR_CONTACT_COMPANY_NAME), cpid),
        job_title: prop_str(props.get(PR_CONTACT_JOB_TITLE), cpid),
        department: prop_str(props.get(PR_CONTACT_DEPARTMENT), cpid),
        business_phone: prop_str(props.get(PR_CONTACT_BUSINESS_PHONE), cpid),
        home_phone: prop_str(props.get(PR_CONTACT_HOME_PHONE), cpid),
        mobile_phone,
        email,
    })
}

pub fn guess_mime(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        "txt" | "log" | "md" | "py" | "sh" | "sql" | "yaml" | "yml" | "ini" | "cfg" => {
            "text/plain; charset=utf-8"
        }
        "html" | "htm" => "text/html; charset=utf-8",
        "json" => "application/json",
        "xml" => "application/xml",
        "csv" => "text/csv; charset=utf-8",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "eml" => "message/rfc822",
        _ => "application/octet-stream",
    }
}

pub fn url_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => {
                out.push('%');
                out.push(hex_upper(b >> 4));
                out.push(hex_upper(b & 0x0F));
            }
        }
    }
    out
}

fn hex_upper(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        _ => (b'A' + (n - 10)) as char,
    }
}

fn rewrite_inline_cids(
    html: &str,
    attachments: &[AttachmentInfo],
    folder_path: &str,
    msg_index: i64,
    pst_path: Option<&str>,
) -> String {
    if !html.contains("cid:") && !html.contains("CID:") {
        return html.to_string();
    }
    let encoded_folder = url_encode_component(folder_path);
    let pst_suffix = pst_path
        .filter(|s| !s.is_empty())
        .map(|s| format!("&pst_path={}", url_encode_component(s)))
        .unwrap_or_default();
    let mut result = html.to_string();

    for att in attachments {
        let url = format!(
            "/api/attachment?folder_path={encoded_folder}&msg_index={msg_index}&att_index={}{pst_suffix}&inline=1",
            att.att_index
        );
        if let Some(ref cid) = att.cid {
            let clean_cid = cid.trim_matches(['<', '>']);
            if !clean_cid.is_empty() {
                result = replace_cid_attr(&result, clean_cid, &url);
            }
        }
        if !att.filename.is_empty() {
            result = replace_cid_attr(&result, &att.filename, &url);
        }
    }
    result
}

fn replace_cid_attr(html: &str, target_cid: &str, url: &str) -> String {
    let lower_html = html.to_ascii_lowercase();
    let lower_target = target_cid.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut pos = 0usize;

    while let Some(rel) = lower_html[pos..].find("cid:") {
        let cid_start = pos + rel;
        // Check if preceded by src=" or src=' or src="<
        let before = &lower_html[pos..cid_start];
        if before.ends_with("src=\"") || before.ends_with("src='") {
            let quote = lower_html.as_bytes()[cid_start - 1];
            let after_cid = cid_start + 4;
            if let Some(q_rel) = lower_html[after_cid..].find(quote as char) {
                let val_end = after_cid + q_rel;
                let inner = lower_html[after_cid..val_end].trim_matches(['<', '>']);
                if inner == lower_target {
                    out.push_str(&html[pos..cid_start]);
                    out.push_str(url);
                    pos = val_end;
                    continue;
                }
            }
        }
        out.push_str(&html[pos..cid_start + 4]);
        pos = cid_start + 4;
    }
    out.push_str(&html[pos..]);
    out
}

fn parse_headers_map(headers: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut cur_key: Option<String> = None;
    let mut cur_val = String::new();

    for line in headers.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if cur_key.is_some() {
                cur_val.push(' ');
                cur_val.push_str(line.trim());
            }
        } else if let Some((k, v)) = line.split_once(':') {
            if let Some(prev_k) = cur_key.take() {
                let decoded = decode_rfc2047(cur_val.trim());
                map.entry(prev_k)
                    .and_modify(|e: &mut String| {
                        e.push_str(", ");
                        e.push_str(&decoded);
                    })
                    .or_insert(decoded);
            }
            cur_key = Some(k.trim().to_ascii_lowercase());
            cur_val = v.trim().to_string();
        }
    }
    if let Some(prev_k) = cur_key {
        let decoded = decode_rfc2047(cur_val.trim());
        map.entry(prev_k)
            .and_modify(|e: &mut String| {
                e.push_str(", ");
                e.push_str(&decoded);
            })
            .or_insert(decoded);
    }
    map
}

fn decode_rfc2047(input: &str) -> String {
    if !input.contains("=?") {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("=?") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end_rel) = after.find("?=") {
            let token = &after[..end_rel];
            let mut parts = token.splitn(3, '?');
            if let (Some(charset), Some(enc), Some(payload)) =
                (parts.next(), parts.next(), parts.next())
            {
                let decoded_bytes = match enc.to_ascii_uppercase().as_str() {
                    "B" => base64_decode(payload),
                    "Q" => q_decode(payload),
                    _ => payload.as_bytes().to_vec(),
                };
                let text = if let Some(encoding) =
                    encoding_rs::Encoding::for_label(charset.as_bytes())
                {
                    encoding.decode(&decoded_bytes).0.into_owned()
                } else {
                    String::from_utf8_lossy(&decoded_bytes).into_owned()
                };
                out.push_str(&text);
                rest = &after[end_rel + 2..];
                continue;
            }
        }
        out.push_str("=?");
        rest = after;
    }
    out.push_str(rest);
    out
}

fn base64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in s.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    out
}

fn q_decode(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'_' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'=' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
            out.push(b'=');
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

fn parse_recipients_from_headers(headers: &str) -> Vec<RecipientInfo> {
    let map = parse_headers_map(headers);
    let mut out = Vec::new();
    for (r_type, key) in [("to", "to"), ("cc", "cc"), ("bcc", "bcc")] {
        if let Some(val) = map.get(key) {
            for (name, email) in parse_address_list(val) {
                if !name.is_empty() || !email.is_empty() {
                    out.push(RecipientInfo {
                        name: if name.is_empty() { email.clone() } else { name },
                        email,
                        r_type: r_type.to_string(),
                    });
                }
            }
        }
    }
    out
}

fn parse_address_list(raw: &str) -> Vec<(String, String)> {
    let mut items = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in raw.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                cur.push(ch);
            }
            ',' | ';' if !in_quotes => {
                let t = cur.trim();
                if !t.is_empty() {
                    items.push(split_display_addr(t));
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    let t = cur.trim();
    if !t.is_empty() {
        items.push(split_display_addr(t));
    }
    items
}

fn split_display_addr(raw: &str) -> (String, String) {
    let t = raw.trim();
    if let (Some(lt), Some(gt)) = (t.rfind('<'), t.rfind('>')) {
        if lt < gt {
            let name = t[..lt].trim().trim_matches('"').trim().to_string();
            let email = t[lt + 1..gt].trim().to_string();
            return (name, email);
        }
    }
    if t.contains('@') && !t.contains(' ') {
        (String::new(), t.to_string())
    } else {
        (t.trim_matches('"').to_string(), String::new())
    }
}

fn collapse_snippet(text: &str) -> String {
    let mut out = String::with_capacity(164);
    let mut last_space = true;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
        if out.chars().count() >= 160 {
            break;
        }
    }
    out.trim().to_string()
}

pub fn html_to_snippet(html: &str) -> String {
    let mut out = String::with_capacity(164);
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut skip_tag: Option<&'static str> = None;
    let mut last_space = true;

    while i < len && out.chars().count() < 160 {
        if bytes[i] == b'<' {
            let close = bytes[i..].iter().position(|&b| b == b'>');
            let Some(rel_end) = close else {
                break;
            };
            let tag_raw = &html[i + 1..i + rel_end];
            let tag_lower = tag_raw.trim().to_ascii_lowercase();
            if let Some(target) = skip_tag {
                if tag_lower.starts_with('/') && tag_lower[1..].trim_start().starts_with(target) {
                    skip_tag = None;
                }
            } else if tag_lower.starts_with("script") {
                skip_tag = Some("script");
            } else if tag_lower.starts_with("style") {
                skip_tag = Some("style");
            } else if tag_lower.starts_with("head") && !tag_lower.starts_with("header") {
                skip_tag = Some("head");
            } else if !last_space {
                out.push(' ');
                last_space = true;
            }
            i += rel_end + 1;
        } else if skip_tag.is_some() {
            i += 1;
        } else if bytes[i] == b'&' {
            if let Some(semi) = bytes[i..(i + 12).min(len)].iter().position(|&b| b == b';') {
                let ent = &html[i + 1..i + semi];
                let ch = match ent {
                    "nbsp" => ' ',
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "#39" | "apos" => '\'',
                    _ => ' ',
                };
                if ch == ' ' {
                    if !last_space {
                        out.push(' ');
                        last_space = true;
                    }
                } else {
                    out.push(ch);
                    last_space = false;
                }
                i += semi + 1;
            } else {
                out.push('&');
                last_space = false;
                i += 1;
            }
        } else {
            let ch = html[i..].chars().next().unwrap_or(' ');
            if ch.is_whitespace() {
                if !last_space {
                    out.push(' ');
                    last_space = true;
                }
            } else {
                out.push(ch);
                last_space = false;
            }
            i += ch.len_utf8();
        }
    }
    out.trim().to_string()
}

pub fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            _ => out.push(ch),
        }
    }
    out
}
