//! Application state, update logic and layout.

use crate::batch::{self, Batch, Source};
use crate::ble::{self, Device, PrintEvent};
use crate::field::{self, InlineIcons};
use crate::label::{self, Align, FontFamily, FontSize, Frame, Label, Mode, Tape, MAX_PADDING};
use crate::library::{self, PACKS};
use crate::protocol::{self, PrintResult};
use crate::render::{self, Icon};
use crate::store::{Favorite, SavedPrinter, Stored, HISTORY_LEN};
use crate::theme::{self, ACCENT, DANGER, LINE, MUTED, TEXT, UI_BOLD, WARNING};
use iced::keyboard::{self, key, Key};
use iced::widget::{
    button, column, container, image, mouse_area, opaque, pick_list, progress_bar, row, rule, scrollable, slider, space,
    stack, svg, text, text_editor, text_input, toggler, tooltip, Column, Row,
};
use iced::{Alignment, Background, Color, ContentFit, Element, Length, Subscription, Task};
use std::collections::VecDeque;
use std::ops::Range;
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum Edit {
    /// New content of text field 0 or 1.
    Field(usize, String),
    TwoLines(bool),
    Font(FontSize),
    Family(FontFamily),
    Bold,
    Underline,
    Outline,
    Invert,
    Frame(Frame),
    Align(Align),
    Tape(Tape),
    Mode(Mode),
    Barcode(String),
    /// Text (e.g. an emoji) placed at the cursor.
    Insert(String),
    Date(bool),
    Padding(u8),
    /// An icon placed at the cursor.
    InsertSvg(String),
    /// Takes an icon out of the label, wherever it is used.
    RemoveSvg(usize),
    Replace(Label),
    Template(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    Printers,
    Settings,
    Library,
    Emoji,
}

#[derive(Debug, Clone)]
pub enum Message {
    Edit(Edit),
    Cursor(usize, Range<usize>),
    Advanced(bool),
    Show(Option<Overlay>),
    Scan,
    Scanned(Result<Vec<Device>, String>),
    Connect(Device),
    Connected(Result<Device, String>),
    /// Result of the silent attempt at startup.
    Restored(Result<Device, String>),
    LinkLost,
    /// Disconnects and forgets the printer.
    Forget,
    Print,
    Printing(PrintEvent),
    /// Finish the current label and skip the rest of the job.
    StopPrinting,
    Copies(usize),
    Series(Series),
    /// First (0) or last (1) number of a series.
    Number(usize, String),
    List(text_editor::Action),
    ListHeader(bool),
    OpenList,
    ListOpened(Option<String>),
    /// Name typed for a new template; `None` closes the field.
    Naming(Option<String>),
    SaveFavorite,
    RemoveFavorite(usize),
    Undo,
    DismissToast(u64),
    CopyLink,
    PasteLink,
    LinkPasted(Option<String>),
    Open,
    Opened(Option<Result<Label, String>>),
    Save,
    Saved(Option<Result<String, String>>),
    ImportSvg,
    Imported(Option<Result<String, String>>),
    LibraryPack(Option<usize>),
    LibraryQuery(String),
    Stretch(u8),
    ScanSeconds(u8),
    EnsureMac(bool),
    Persist,
    Key(keyboard::Event),
}

enum Link {
    /// Not connected. With a remembered printer, printing connects on demand.
    Offline,
    Connecting(String),
    Online(Device),
}

/// Where the values for `{1}`, `{2}`… come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Series {
    Single,
    Numbers,
    List,
}

/// The labels being printed, one transfer after the other.
struct Job {
    design: Label,
    address: String,
    queue: VecDeque<Vec<Vec<u8>>>,
    total: usize,
    done: usize,
    stopping: bool,
}

/// What a toast can take back.
enum Undo {
    Label(Box<Label>),
    Favorite(usize, Box<Favorite>),
}

enum Scan {
    Idle,
    Running,
    Done(Result<Vec<Device>, String>),
}

#[derive(Clone, Copy)]
enum Stage {
    Connecting,
    Sending { sent: usize, total: usize },
    Printing,
}

/// A library search result, ready to draw.
struct Hit {
    name: &'static str,
    svg: &'static str,
    handle: svg::Handle,
}

struct Toast {
    id: u64,
    tone: Color,
    icon: &'static str,
    title: String,
    detail: String,
    undo: Option<Undo>,
}

pub struct App {
    stored: Stored,
    label: Label,
    /// Parsed `label.custom_icon_svgs`, index-aligned (`None` = unusable).
    icons: Vec<Option<Icon>>,
    inline: InlineIcons,
    /// `line1` and `line2` as shown in the text fields, with icons as characters.
    fields: [String; 2],
    /// Names of `stored.history` entries, in the same notation.
    history_names: Vec<String>,
    /// Field and character range where icons and emoji are inserted.
    cursor: (usize, Range<usize>),
    preview: image::Handle,
    label_width: usize,
    /// Nothing would be burned.
    blank: bool,
    link: Link,
    scan: Scan,
    printing: Option<Stage>,
    job: Option<Job>,
    // What to print around the label. Not saved: it belongs to one session.
    copies: usize,
    series: Series,
    numbers: [String; 2],
    list: text_editor::Content,
    list_header: bool,
    /// The labels Print would make, or why it cannot.
    plan: Result<Vec<batch::Row>, String>,
    warning: Option<String>,
    naming: Option<String>,
    toast: Option<Toast>,
    overlay: Option<Overlay>,
    /// `None` searches every pack.
    library_pack: Option<usize>,
    library_query: String,
    library_hits: Vec<Hit>,
    dirty: bool,
}

const LIBRARY_LIMIT: usize = 160;
const FIELD_IDS: [&str; 2] = ["line1", "line2"];

fn today() -> String {
    chrono::Local::now().format("%-m/%-d/%y").to_string()
}

impl App {
    pub fn boot() -> (Self, Task<Message>) {
        let mut app = Self::new(Stored::load());
        let task = match app.stored.printer.clone() {
            Some(saved) => {
                app.link = Link::Connecting(saved.address.clone());
                Task::perform(ble::connect(saved.address), Message::Restored)
            }
            None => Task::none(),
        };
        (app, Task::batch([task, iced::widget::operation::focus(FIELD_IDS[0])]))
    }

    fn new(stored: Stored) -> Self {
        let mut app = Self {
            label: Label::default(),
            icons: Vec::new(),
            inline: InlineIcons::default(),
            fields: Default::default(),
            history_names: Vec::new(),
            cursor: (0, 0..0),
            preview: image::Handle::from_rgba(1, 1, vec![0; 4]),
            label_width: 0,
            blank: true,
            link: Link::Offline,
            scan: Scan::Idle,
            printing: None,
            job: None,
            copies: 1,
            series: Series::Single,
            numbers: ["1".into(), "10".into()],
            list: text_editor::Content::new(),
            list_header: false,
            plan: Ok(vec![batch::Row::new()]),
            warning: None,
            naming: None,
            toast: None,
            overlay: None,
            library_pack: None,
            library_query: String::new(),
            library_hits: Vec::new(),
            dirty: false,
            stored,
        };
        app.load_label(app.stored.draft.clone());
        app.refresh();
        app.name_history();
        app
    }

    pub fn title(&self) -> String {
        "TapeCraft".into()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut active = vec![keyboard::listen().map(Message::Key)];
        if self.dirty {
            active.push(iced::time::every(Duration::from_millis(800)).map(|_| Message::Persist));
        }
        if let Link::Online(device) = &self.link {
            active.push(Subscription::run_with(device.address.clone(), ble::link_lost).map(|()| Message::LinkLost));
        }
        Subscription::batch(active)
    }

    fn reparse_icons(&mut self) {
        self.icons = self.label.custom_icon_svgs.iter().map(|svg| render::parse_svg(svg).ok()).collect();
    }

    fn load_label(&mut self, mut label: Label) {
        // The separate leading symbol prints exactly like text in front of line 1,
        // so fold it in there, where it can be seen and edited.
        if !label.icon.is_empty() {
            label.line1 = format!("{} {}", label.icon, label.line1);
            label.icon.clear();
        }
        self.label = label;
        self.reparse_icons();
        self.show_fields();
        self.cursor_to_end(0);
    }

    fn show_fields(&mut self) {
        let l = &self.label;
        self.fields = [&l.line1, &l.line2].map(|line| self.inline.show(line, &l.custom_icon_svgs, &self.icons));
    }

    fn cursor_to_end(&mut self, line: usize) {
        let end = field::length(&self.fields[line]);
        self.cursor = (line, end..end);
    }

    fn set_fields(&mut self, fields: [String; 2]) {
        let before = self.label.custom_icon_svgs.clone();
        self.inline.store(&mut self.label, &self.icons, [&fields[0], &fields[1]]);
        if self.label.custom_icon_svgs != before {
            self.reparse_icons();
        }
        self.show_fields();
    }

    /// Puts text or an icon character at the cursor, replacing the selection.
    fn insert(&mut self, text: &str) {
        if self.label.mode.is_code() {
            self.label.barcode.push_str(text);
            return;
        }
        let (line, range) = self.cursor.clone();
        let line = if self.label.two_lines { line } else { 0 };
        let (content, position) = field::splice(&self.fields[line], range, text);
        let mut fields = self.fields.clone();
        fields[line] = content;
        self.set_fields(fields);
        self.cursor = (line, position..position);
    }

    /// Hands the keyboard back to the text field, at the remembered cursor.
    fn focus_text(&self) -> Task<Message> {
        use iced::widget::operation::{focus, move_cursor_to};
        let (line, range) = &self.cursor;
        focus(FIELD_IDS[*line]).chain(move_cursor_to(FIELD_IDS[*line], range.end))
    }

    fn name_history(&mut self) {
        self.history_names = self
            .stored
            .history
            .iter()
            .map(|l| {
                let icons: Vec<_> = l.custom_icon_svgs.iter().map(|svg| render::parse_svg(svg).ok()).collect();
                let [line1, line2] = [&l.line1, &l.line2].map(|line| self.inline.show(line, &l.custom_icon_svgs, &icons));
                Label { line1, line2, ..l.clone() }.summary()
            })
            .collect();
    }

    fn search_library(&mut self) {
        self.library_hits = library::search(self.library_pack, &self.library_query, LIBRARY_LIMIT)
            .into_iter()
            .map(|icon| Hit { name: &icon.name, svg: &icon.svg, handle: svg::Handle::from_memory(icon.svg.as_bytes()) })
            .collect();
    }

    fn label_dots(&self) -> usize {
        self.label_width * self.stored.stretch as usize
    }

    /// Why the label cannot be printed right now, if so.
    fn obstacle(&self) -> Option<&str> {
        if let Err(problem) = &self.plan {
            Some(problem)
        } else if self.blank {
            Some("Type a text or add an icon to get started.")
        } else if self.label_dots() > protocol::MAX_LABEL_DOTS {
            Some("This label is too long to print. Shorten the text or lower the stretch.")
        } else {
            None
        }
    }

    fn batch(&self) -> Batch {
        let source = match self.series {
            Series::Single => Source::Single,
            Series::Numbers => Source::Numbers { from: self.numbers[0].clone(), to: self.numbers[1].clone() },
            Series::List => Source::List { text: self.list.text(), header: self.list_header },
        };
        Batch { copies: self.copies, source }
    }

    fn label_count(&self) -> usize {
        self.plan.as_ref().map_or(1, |rows| rows.len() * self.copies)
    }

    /// The printer a job would go to: the connected one, or else the remembered one.
    fn target(&self) -> Option<String> {
        match &self.link {
            Link::Online(device) => Some(device.address.clone()),
            Link::Connecting(address) => Some(address.clone()),
            Link::Offline => self.stored.printer.as_ref().map(|p| p.address.clone()),
        }
    }

    /// Re-rasterizes the label and rebuilds the on-screen preview.
    fn refresh(&mut self) {
        let batch = self.batch();
        self.plan = batch.rows(&self.label);
        // A series shows its first label.
        let mut shown = self.label.clone();
        self.warning = match &self.plan {
            Ok(rows) => {
                shown = batch::fill(&self.label, &rows[0]);
                batch.warning(&self.label, rows)
            }
            Err(_) => self.label.warning(),
        };
        let bitmap = render::build(&shown, &self.icons, &today());
        let stretch = self.stored.stretch as usize;
        let dots = bitmap.w * stretch;
        let scale = (1600 / dots.max(1)).clamp(1, 3);
        let preview = render::preview(&bitmap, &self.label, stretch, scale);
        self.label_width = bitmap.w;
        self.blank = !bitmap.ink.contains(&true) || (shown.mode.is_code() && shown.barcode.trim().is_empty());
        self.preview = image::Handle::from_rgba(preview.width, preview.height, preview.rgba);
    }

    fn toast(&mut self, tone: Color, icon: &'static str, title: impl Into<String>, detail: impl Into<String>) -> Task<Message> {
        let id = self.toast.as_ref().map_or(0, |t| t.id + 1);
        self.toast = Some(Toast { id, tone, icon, title: title.into(), detail: detail.into(), undo: None });
        // Problems need time to read and act on.
        let seconds = if tone == DANGER { 15 } else { 6 };
        Task::perform(async move { tokio::time::sleep(Duration::from_secs(seconds)).await }, move |_| Message::DismissToast(id))
    }

    fn toast_undo(&mut self, title: impl Into<String>, detail: &str, undo: Undo) -> Task<Message> {
        let task = self.toast(ACCENT, "check", title, detail);
        self.toast.as_mut().expect("just set").undo = Some(undo);
        task
    }

    fn apply(&mut self, edit: Edit) {
        let l = &mut self.label;
        match edit {
            Edit::Field(line, v) => {
                let mut fields = self.fields.clone();
                fields[line] = v;
                self.set_fields(fields);
            }
            Edit::TwoLines(v) => {
                l.two_lines = v;
                self.cursor_to_end(v as usize);
            }
            Edit::Font(v) => l.font = v,
            Edit::Family(v) => l.font_family = v,
            Edit::Bold => l.bold = !l.bold,
            Edit::Underline => l.underline = !l.underline,
            Edit::Outline => l.outline = !l.outline,
            Edit::Invert => l.invert = !l.invert,
            Edit::Frame(v) => l.frame = v,
            Edit::Align(v) => l.align = v,
            Edit::Tape(v) => l.tape = v,
            Edit::Mode(v) => l.mode = v,
            Edit::Barcode(v) => l.barcode = v,
            Edit::Insert(v) => self.insert(&v),
            Edit::Date(v) => l.date = v,
            Edit::Padding(v) => l.padding = v.min(MAX_PADDING),
            Edit::InsertSvg(svg) => {
                if let Ok(icon) = render::parse_svg(&svg) {
                    let glyph = self.inline.glyph(&svg, &icon);
                    self.insert(&glyph.to_string());
                }
            }
            Edit::RemoveSvg(i) => {
                match (self.is_inline(i), self.icons.get(i)) {
                    (true, Some(Some(icon))) => {
                        let glyph = self.inline.glyph(&self.label.custom_icon_svgs[i], icon);
                        let fields = self.fields.clone().map(|f| f.replace(glyph, ""));
                        self.set_fields(fields);
                    }
                    (_, Some(_)) => {
                        // Icons after the removed one move up, so rewrite their tokens.
                        let fields = self.fields.clone();
                        self.label.custom_icon_svgs.remove(i);
                        (self.label.line1, self.label.line2) = Default::default();
                        self.reparse_icons();
                        self.set_fields(fields);
                    }
                    (_, None) => {}
                }
                self.cursor_to_end(self.cursor.0);
            }
            Edit::Replace(label) => self.load_label(label),
            Edit::Template(i) => {
                if let Some(t) = label::TEMPLATES.get(i) {
                    let mut label = self.label.clone();
                    (t.apply)(&mut label);
                    // A template is a fresh start: icons of the previous text go with it.
                    label.custom_icon_svgs.clear();
                    self.load_label(label);
                }
            }
        }
        self.dirty = true;
        self.refresh();
    }

    /// Whether icon `i` sits in the text (as opposed to leading line 1).
    fn is_inline(&self, i: usize) -> bool {
        let l = &self.label;
        [&l.line1, &l.line2].into_iter().any(|line| render::parse_runs(line, &self.icons).iter().any(|r| r.icon_index == Some(i)))
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Edit(edit) => {
                let task = match &edit {
                    // iced keeps the cursor index when a typed `[SVG n]` shrinks to one icon.
                    Edit::Field(line, typed) => Some((*line, typed.clone())),
                    _ => None,
                };
                let refocus = matches!(edit, Edit::Insert(_) | Edit::InsertSvg(_) | Edit::TwoLines(_) | Edit::Template(_) | Edit::Replace(_));
                if refocus {
                    self.overlay = None;
                }
                let replaced = match edit {
                    Edit::Replace(_) => Some(("Label loaded", self.label.clone())),
                    Edit::Template(_) => Some(("Template applied", self.label.clone())),
                    _ => None,
                };
                self.apply(edit);
                if let Some((title, before)) = replaced
                    && before != self.label
                {
                    let toast = self.toast_undo(title, "It replaced your previous label.", Undo::Label(Box::new(before)));
                    let focus = if self.label.mode == Mode::Text { self.focus_text() } else { Task::none() };
                    return Task::batch([toast, focus]);
                }
                if let Some((line, typed)) = task
                    && typed != self.fields[line]
                {
                    let shown = &self.fields[line];
                    let tail = typed.chars().rev().zip(shown.chars().rev()).take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum::<usize>();
                    let position = field::length(&shown[..shown.len() - tail]);
                    self.cursor = (line, position..position);
                    return self.focus_text();
                }
                if refocus && self.label.mode == Mode::Text {
                    return self.focus_text();
                }
            }
            Message::Cursor(line, range) => self.cursor = (line, range),
            Message::Advanced(open) => {
                self.stored.advanced = open;
                self.dirty = true;
            }
            Message::Show(overlay) => {
                self.overlay = overlay;
                if overlay == Some(Overlay::Printers) && matches!(self.scan, Scan::Idle) {
                    return self.update(Message::Scan);
                }
                if overlay == Some(Overlay::Library) {
                    self.search_library();
                    return iced::widget::operation::focus("library-search");
                }
            }
            Message::Scan => {
                self.scan = Scan::Running;
                let wait = Duration::from_secs(self.stored.scan_seconds as u64);
                return Task::perform(ble::scan(wait, self.stored.ensure_mac), Message::Scanned);
            }
            Message::Scanned(result) => self.scan = Scan::Done(result),
            Message::Connect(device) => {
                self.link = Link::Connecting(device.address.clone());
                return Task::perform(ble::connect(device.address), Message::Connected);
            }
            Message::Connected(Ok(device)) | Message::Restored(Ok(device)) => {
                // The user may have cancelled or picked another printer meanwhile.
                if matches!(&self.link, Link::Connecting(address) if *address == device.address) {
                    self.set_online(device);
                    if self.overlay == Some(Overlay::Printers) {
                        self.overlay = None;
                    }
                }
            }
            Message::Connected(Err(error)) => {
                if matches!(self.link, Link::Connecting(_)) {
                    self.link = Link::Offline;
                    return self.toast(DANGER, "alert", "Could not connect", error);
                }
            }
            // The printer is often simply still switched off at startup; printing reconnects.
            Message::Restored(Err(error)) => {
                eprintln!("printer not reachable at startup: {error}");
                if matches!(self.link, Link::Connecting(_)) {
                    self.link = Link::Offline;
                }
            }
            Message::LinkLost => {
                // While printing, the job itself reconnects and reports the outcome.
                if self.printing.is_none() && matches!(self.link, Link::Online(_)) {
                    self.link = Link::Offline;
                }
            }
            Message::Forget => {
                self.link = Link::Offline;
                self.stored.printer = None;
                self.stored.save();
                return Task::perform(ble::disconnect(), |_| Message::Scan);
            }
            Message::Print => return self.print(),
            Message::Printing(PrintEvent::Connecting) => self.printing = Some(Stage::Connecting),
            Message::Printing(PrintEvent::Connected(device)) => {
                self.set_online(device);
                self.printing = Some(Stage::Sending { sent: 0, total: 1 });
            }
            Message::Printing(PrintEvent::Progress { sent, total }) => {
                self.printing = Some(if sent < total { Stage::Sending { sent, total } } else { Stage::Printing });
            }
            Message::Printing(PrintEvent::Done(result)) => {
                if result.is_err() {
                    self.link = Link::Offline;
                }
                if let (Ok(PrintResult::Success | PrintResult::SuccessLowBattery), Some(job)) = (&result, &mut self.job) {
                    job.done += 1;
                    if !job.stopping && !job.queue.is_empty() {
                        return self.print_next();
                    }
                }
                self.printing = None;
                return self.finish_print(result);
            }
            Message::StopPrinting => {
                if let Some(job) = &mut self.job {
                    job.stopping = true;
                }
            }
            Message::Copies(n) => {
                self.copies = n.clamp(1, batch::MAX_LABELS);
                self.refresh();
            }
            Message::Series(series) => {
                self.series = series;
                self.refresh();
            }
            Message::Number(i, value) => {
                self.numbers[i] = value;
                self.refresh();
            }
            Message::List(action) => {
                let edited = action.is_edit();
                self.list.perform(action);
                if edited {
                    self.refresh();
                }
            }
            Message::ListHeader(v) => {
                self.list_header = v;
                self.refresh();
            }
            Message::OpenList => {
                return Task::perform(
                    async {
                        let file = rfd::AsyncFileDialog::new().add_filter("List", &["csv", "tsv", "txt"]).set_title("Open list").pick_file().await?;
                        let bytes = file.read().await;
                        // Spreadsheets on Windows still export Latin-1 by default.
                        Some(String::from_utf8(bytes).unwrap_or_else(|e| e.into_bytes().into_iter().map(char::from).collect()))
                    },
                    Message::ListOpened,
                );
            }
            Message::ListOpened(None) => {}
            Message::ListOpened(Some(text)) => {
                if text.len() > label::MAX_FILE_BYTES {
                    return self.toast(DANGER, "alert", "Could not open list", "The list must be 1 MB or smaller.");
                }
                self.list = text_editor::Content::with_text(&text);
                self.refresh();
            }
            Message::Naming(name) => {
                let opened = self.naming.is_none() && name.is_some();
                self.naming = name;
                if opened {
                    return iced::widget::operation::focus("template-name");
                }
            }
            Message::SaveFavorite => {
                let Some(name) = self.naming.take_if(|n| !n.trim().is_empty()) else { return Task::none() };
                let favorite = Favorite { name: name.trim().into(), label: self.label.clone() };
                match self.stored.favorites.iter_mut().find(|f| f.name == favorite.name) {
                    Some(existing) => *existing = favorite,
                    None => self.stored.favorites.push(favorite),
                }
                self.dirty = true;
            }
            Message::RemoveFavorite(i) => {
                if i < self.stored.favorites.len() {
                    let favorite = self.stored.favorites.remove(i);
                    self.dirty = true;
                    return self.toast_undo("Template deleted", &favorite.name.clone(), Undo::Favorite(i, Box::new(favorite)));
                }
            }
            Message::Undo => match self.toast.take().and_then(|t| t.undo) {
                Some(Undo::Label(label)) => self.apply(Edit::Replace(*label)),
                Some(Undo::Favorite(i, favorite)) => {
                    let favorites = &mut self.stored.favorites;
                    favorites.insert(i.min(favorites.len()), *favorite);
                    self.dirty = true;
                }
                None => {}
            },
            Message::DismissToast(id) => {
                if self.toast.as_ref().is_some_and(|t| t.id == id) {
                    self.toast = None;
                }
            }
            Message::CopyLink => {
                return match crate::share::to_link(&self.label) {
                    Ok(link) => Task::batch([
                        iced::clipboard::write(link),
                        self.toast(ACCENT, "check", "Link copied", "Send it to someone who uses TapeCraft. It contains the whole label."),
                    ]),
                    Err(e) => self.toast(DANGER, "alert", "Could not create the link", e),
                };
            }
            Message::PasteLink => return iced::clipboard::read().map(Message::LinkPasted),
            Message::LinkPasted(text) => {
                return match crate::share::from_text(&text.unwrap_or_default()) {
                    Ok(label) => self.update(Message::Edit(Edit::Replace(label))),
                    Err(e) => self.toast(DANGER, "alert", "Could not open the link", e),
                };
            }
            Message::Open => {
                return Task::perform(
                    async {
                        let file = rfd::AsyncFileDialog::new()
                            .add_filter("TapeCraft label", &["json"])
                            .set_title("Open label")
                            .pick_file()
                            .await?;
                        let bytes = file.read().await;
                        Some(String::from_utf8(bytes).map_err(|_| "The file is not text.".to_string()).and_then(|s| label::parse(&s)))
                    },
                    Message::Opened,
                );
            }
            Message::Opened(Some(Ok(label))) => return self.update(Message::Edit(Edit::Replace(label))),
            Message::Opened(Some(Err(e))) => return self.toast(DANGER, "alert", "Could not open label", e),
            Message::Opened(None) | Message::Saved(None) | Message::Imported(None) => {}
            Message::Save => {
                let json = match label::serialize(&self.label) {
                    Ok(json) => json,
                    Err(e) => return self.toast(DANGER, "alert", "Could not save", e),
                };
                let name = self.label.file_name();
                return Task::perform(
                    async move {
                        let file = rfd::AsyncFileDialog::new()
                            .add_filter("TapeCraft label", &["json"])
                            .set_file_name(name)
                            .save_file()
                            .await?;
                        Some(file.write(json.as_bytes()).await.map(|_| file.file_name()).map_err(|e| e.to_string()))
                    },
                    Message::Saved,
                );
            }
            Message::Saved(Some(Ok(name))) => return self.toast(ACCENT, "check", "Label saved", name),
            Message::Saved(Some(Err(e))) => return self.toast(DANGER, "alert", "Could not save", e),
            Message::ImportSvg => {
                return Task::perform(
                    async {
                        let file = rfd::AsyncFileDialog::new().add_filter("SVG image", &["svg"]).pick_file().await?;
                        let bytes = file.read().await;
                        Some(String::from_utf8(bytes).map_err(|_| "The SVG is not valid UTF-8.".to_string()))
                    },
                    Message::Imported,
                );
            }
            Message::Imported(Some(result)) => match result.and_then(|svg| render::import_svg(&svg)) {
                Ok(svg) => return self.update(Message::Edit(Edit::InsertSvg(svg))),
                Err(e) => return self.toast(DANGER, "alert", "Could not use this SVG", e),
            },
            Message::LibraryPack(pack) => {
                self.library_pack = pack;
                self.search_library();
            }
            Message::LibraryQuery(q) => {
                self.library_query = q;
                self.search_library();
            }
            Message::Stretch(v) => {
                self.stored.stretch = v.clamp(1, 4);
                self.dirty = true;
                self.refresh();
            }
            Message::ScanSeconds(v) => {
                self.stored.scan_seconds = v.clamp(2, 30);
                self.dirty = true;
            }
            Message::EnsureMac(v) => {
                self.stored.ensure_mac = v;
                self.dirty = true;
            }
            Message::Persist => {
                self.stored.draft = self.label.clone();
                self.stored.save();
                self.dirty = false;
            }
            Message::Key(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                if key == Key::Named(key::Named::Escape) {
                    self.overlay = None;
                } else if modifiers.command() {
                    match key.as_ref() {
                        Key::Character("p") => return self.print(),
                        Key::Character("s") => return self.update(Message::Save),
                        Key::Character("o") => return self.update(Message::Open),
                        _ => {}
                    }
                }
            }
            Message::Key(_) => {}
        }
        Task::none()
    }

    fn set_online(&mut self, device: Device) {
        self.stored.printer = Some(SavedPrinter { address: device.address.clone(), name: device.name.clone() });
        self.dirty = true;
        self.link = Link::Online(device);
    }

    fn print(&mut self) -> Task<Message> {
        if self.printing.is_some() || self.obstacle().is_some() {
            return Task::none();
        }
        let Some(address) = self.target() else {
            return self.update(Message::Show(Some(Overlay::Printers)));
        };
        let Ok(rows) = &self.plan else { return Task::none() };
        // Everything is prepared up front, so a bad label is found before any tape is used.
        let mut queue = VecDeque::new();
        for (i, row) in rows.iter().enumerate() {
            let bitmap = render::build_print(&batch::fill(&self.label, row), &self.icons, &today());
            match protocol::pack_columns(&bitmap.ink, bitmap.w, self.stored.stretch as usize) {
                Ok(columns) => queue.extend(std::iter::repeat_n(protocol::print_job(&columns), self.copies)),
                Err(e) => {
                    let detail = batch::numbered(i, rows.len(), e);
                    return self.toast(DANGER, "alert", "Label too long", detail);
                }
            }
        }
        self.overlay = None;
        self.job = Some(Job { design: self.label.clone(), address, total: queue.len(), queue, done: 0, stopping: false });
        self.print_next()
    }

    fn print_next(&mut self) -> Task<Message> {
        let Some((address, writes)) = self.job.as_mut().and_then(|job| Some((job.address.clone(), job.queue.pop_front()?))) else {
            return Task::none();
        };
        self.printing = Some(Stage::Connecting);
        Task::run(ble::print(address, writes), Message::Printing)
    }

    fn finish_print(&mut self, result: Result<PrintResult, String>) -> Task<Message> {
        let (mut done, mut total) = (0, 1);
        if let Some(job) = self.job.take() {
            (done, total) = (job.done, job.total);
            if done > 0 {
                self.remember(job.design);
            }
        }
        let count = if total > 1 { format!(" {done} of {total} labels were printed.") } else { String::new() };
        match result {
            Ok(PrintResult::Success | PrintResult::SuccessLowBattery) if total > 1 && done < total => self.toast(WARNING, "alert", "Stopped", count.trim()),
            Ok(PrintResult::Success) if total > 1 => self.toast(ACCENT, "check", format!("Printed {total} labels"), "Tear them off and cut them apart."),
            Ok(PrintResult::Success) => self.toast(ACCENT, "check", "Printed", "Tear off your label."),
            Ok(PrintResult::SuccessLowBattery) => self.toast(WARNING, "check", "Printed · battery low", "Charge the LetraTag soon."),
            Ok(PrintResult::NoCassette) => self.toast(DANGER, "alert", "No cassette detected", format!("Open the lid, insert a LetraTag cassette and try again.{count}")),
            Ok(PrintResult::LowBattery) => self.toast(DANGER, "alert", "Battery too low", format!("Charge the LetraTag and try again.{count}")),
            Ok(PrintResult::Cancelled) => self.toast(WARNING, "alert", "Print cancelled", format!("The job was cancelled on the printer.{count}")),
            Ok(PrintResult::Failed(code)) => self.toast(DANGER, "alert", "Print failed", format!("The printer reported error code {code}. Try again.{count}")),
            Err(e) => self.toast(DANGER, "alert", "Print failed", format!("{e}{count}")),
        }
    }

    fn remember(&mut self, label: Label) {
        let history = &mut self.stored.history;
        history.retain(|l| *l != label);
        history.insert(0, label);
        history.truncate(HISTORY_LEN);
        self.name_history();
        self.dirty = true;
    }

    // ───────────────────────────── layout ─────────────────────────────

    pub fn view(&self) -> Element<'_, Message> {
        let body = row![self.sidebar(), self.workspace()].spacing(16).padding([0, 16]).height(Length::Fill);
        let base = column![self.header(), container(body).padding([0, 0]).height(Length::Fill), space().height(16)];
        let mut layers: Vec<Element<Message>> = vec![base.into()];
        if let Some(overlay) = self.overlay {
            let content = match overlay {
                Overlay::Printers => self.printers_dialog(),
                Overlay::Settings => self.settings_dialog(),
                Overlay::Library => self.library_dialog(),
                Overlay::Emoji => self.emoji_dialog(),
            };
            let scrim = mouse_area(container(space()).width(Length::Fill).height(Length::Fill).style(theme::scrim))
                .on_press(Message::Show(None));
            layers.push(stack![scrim, container(opaque(content)).center(Length::Fill)].into());
        }
        if let Some(toast) = &self.toast {
            layers.push(container(self.toast_view(toast)).align_right(Length::Fill).padding(iced::Padding::from([64, 20])).into());
        }
        stack(layers).width(Length::Fill).height(Length::Fill).into()
    }

    fn header(&self) -> Element<'_, Message> {
        let logo = svg(svg::Handle::from_memory(include_bytes!("../assets/tapecraft-mark.svg").as_slice())).width(30).height(30);
        let brand = row![logo, text("TapeCraft").font(UI_BOLD).size(18), text("for LetraTag 200B").size(13).color(MUTED)]
            .spacing(10)
            .align_y(Alignment::Center);

        let (dot, status) = match (&self.link, &self.stored.printer) {
            (Link::Online(d), _) => (ACCENT, d.display_name()),
            (Link::Connecting(_), _) => (WARNING, "Connecting…".into()),
            (Link::Offline, Some(p)) => (MUTED, format!("{} · standby", ble::display_name(&p.name))),
            (Link::Offline, None) => (WARNING, "Connect printer".into()),
        };
        let status_dot = container(space()).width(8).height(8).style(move |_| container::Style {
            background: Some(dot.into()),
            border: iced::border::rounded(99),
            ..Default::default()
        });
        let printer = button(row![status_dot, theme::icon("bluetooth", 15.0, TEXT), text(status).size(13)].spacing(8).align_y(Alignment::Center))
            .padding([7, 14])
            .style(theme::chip(matches!(self.link, Link::Online(_))))
            .on_press(Message::Show(Some(Overlay::Printers)));

        let actions = row![
            icon_button("link", "Copy label as link", Message::CopyLink),
            icon_button("paste", "Open label from copied link", Message::PasteLink),
            icon_button("open", "Open label (Ctrl+O)", Message::Open),
            icon_button("save", "Save label (Ctrl+S)", Message::Save),
            printer,
            icon_button("settings", "Settings", Message::Show(Some(Overlay::Settings))),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        container(row![brand, space().width(Length::Fill), actions].align_y(Alignment::Center))
            .padding([12, 20])
            .style(theme::header)
            .into()
    }

    fn sidebar(&self) -> Element<'_, Message> {
        let l = &self.label;
        let edit = Message::Edit;
        let mut sections = Column::new().spacing(22).padding([18, 18]);

        sections = sections.push(segmented(&[(Mode::Text, "Text", "type"), (Mode::Barcode, "Barcode", "barcode"), (Mode::Qr, "QR code", "")], l.mode, move |m| edit(Edit::Mode(m))));

        if l.mode.is_code() {
            let qr = l.mode == Mode::Qr;
            let note = match &self.warning {
                Some(warning) => hint(warning).color(WARNING),
                None if qr => hint("Up to 17 characters, or 25 if only capitals and digits. The code must print square to scan; if it comes out wide, set Stretch to ×1 under Advanced options."),
                None => hint("Letters without accents, digits and punctuation (Code 128)."),
            };
            sections = sections.push(section(
                if qr { "QR code" } else { "Barcode" },
                column![
                    text_input("Text to encode", &l.barcode).on_input(move |v| edit(Edit::Barcode(v))).padding(12).style(theme::input),
                    note,
                ]
                .spacing(8),
            ));
        } else {
            let mut content = column![self.text_field(0, "Your label text")].spacing(10);
            if l.two_lines {
                content = content.push(self.text_field(1, "Second line"));
            }
            content = content.push(
                row![
                    insert_button("image", "Icon", "Thousands of icons to choose from", Message::Show(Some(Overlay::Library))),
                    insert_button("smile", "Emoji", "Emoji and symbols", Message::Show(Some(Overlay::Emoji))),
                    insert_button("upload", "SVG file", "Your own logo or drawing", Message::ImportSvg),
                ]
                .spacing(6),
            );
            if !l.custom_icon_svgs.is_empty() {
                let list = Row::with_children((0..self.icons.len()).map(|i| self.custom_icon_chip(i))).spacing(6).wrap().vertical_spacing(6);
                content = content.push(list);
            }
            content = content.push(labeled_toggle("Second line", l.two_lines, move |v| edit(Edit::TwoLines(v))));
            sections = sections.push(section("Text", content));

            let sizes = segmented(&FontSize::ALL.iter().map(|&s| (s, s.label(), "")).collect::<Vec<_>>(), l.font, move |s| edit(Edit::Font(s)));
            sections = sections.push(section("Size", sizes));
        }

        let templates = Row::with_children(label::TEMPLATES.iter().enumerate().map(|(i, t)| action_chip(t.icon, t.name, edit(Edit::Template(i)))))
            .spacing(6)
            .wrap()
            .vertical_spacing(6);
        sections = sections.push(section("Templates", column![self.favorites(), templates].spacing(10)));
        sections = sections.push(section("Quantity", self.quantity()));

        let open = self.stored.advanced;
        let disclosure = button(
            row![
                column![text("Advanced options").font(UI_BOLD).size(14), hint(&self.style_summary())].spacing(2).width(Length::Fill),
                theme::icon(if open { "chevron_up" } else { "chevron_down" }, 18.0, MUTED),
            ]
            .align_y(Alignment::Center),
        )
        .padding([11, 14])
        .width(Length::Fill)
        .style(theme::chip(false))
        .on_press(Message::Advanced(!open));
        sections = sections.push(disclosure);
        if open {
            sections = self.advanced(sections);
        }

        container(scrollable(sections).height(Length::Fill).spacing(4)).width(392).height(Length::Fill).style(theme::panel).into()
    }

    /// The user's own templates and the field to add one.
    fn favorites(&self) -> Element<'_, Message> {
        let add: Element<Message> = match &self.naming {
            None => action_chip("plus", "Save this label as a template", Message::Naming(Some(self.label.summary()))),
            Some(name) => {
                let exists = self.stored.favorites.iter().any(|f| f.name == name.trim());
                let save = button(text(if exists { "Replace" } else { "Save" }).size(13))
                    .padding([9, 12])
                    .style(theme::chip(true))
                    .on_press_maybe((!name.trim().is_empty()).then_some(Message::SaveFavorite));
                row![
                    text_input("Template name", name)
                        .id("template-name")
                        .on_input(|v| Message::Naming(Some(v)))
                        .on_submit(Message::SaveFavorite)
                        .padding(9)
                        .size(13)
                        .style(theme::input),
                    save,
                    button(theme::icon("x", 14.0, MUTED)).padding(9).style(theme::ghost).on_press(Message::Naming(None)),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .into()
            }
        };
        let mine = self.stored.favorites.iter().enumerate().map(|(i, f)| {
            container(
                row![
                    button(text(&f.name).size(12)).padding([7, 10]).style(theme::ghost).on_press(Message::Edit(Edit::Replace(f.label.clone()))),
                    button(theme::icon("x", 12.0, MUTED)).padding(6).style(theme::ghost).on_press(Message::RemoveFavorite(i)),
                ]
                .align_y(Alignment::Center),
            )
            .style(|_| container::Style { border: iced::border::color(ACCENT).width(1).rounded(10), ..Default::default() })
            .into()
        });
        let mut content = Column::new().spacing(10);
        if !self.stored.favorites.is_empty() {
            content = content.push(Row::with_children(mine).spacing(6).wrap().vertical_spacing(6));
        }
        content.push(add).into()
    }

    /// How many labels to print and what fills them.
    fn quantity(&self) -> Element<'_, Message> {
        let kinds = segmented(&[(Series::Single, "One label", ""), (Series::Numbers, "Numbers", ""), (Series::List, "List", "")], self.series, Message::Series);
        let mut content = column![kinds].spacing(10);
        let insert = || action_chip("plus", "Insert {1}", Message::Edit(Edit::Insert(batch::PLACEHOLDER.into())));
        match self.series {
            Series::Single => {}
            Series::Numbers => {
                let number = |i: usize, placeholder| text_input(placeholder, &self.numbers[i]).on_input(move |v| Message::Number(i, v)).padding(10).style(theme::input);
                content = content.push(row![number(0, "First"), text("to").size(14).color(MUTED), number(1, "Last"), insert()].spacing(8).align_y(Alignment::Center));
                content = content.push(hint("Each number replaces {1}. The preview shows the first label."));
            }
            Series::List => {
                let editor = text_editor(&self.list).placeholder("One label per line").on_action(Message::List).height(110).padding(10).style(theme::editor);
                content = content
                    .push(editor)
                    .push(row![insert(), action_chip("open", "Open CSV", Message::OpenList)].spacing(6))
                    .push(labeled_toggle("First line is a heading", self.list_header, Message::ListHeader))
                    .push(hint("{1} is the first column, {2} the second. The preview shows the first label."));
            }
        }
        let step = |label, n: Option<usize>| button(text(label).size(15).center()).width(32).height(32).padding(0).style(theme::chip(false)).on_press_maybe(n.map(Message::Copies));
        content
            .push(
                row![
                    text(if self.series == Series::Single { "Copies" } else { "Copies of each" }).size(14).width(Length::Fill),
                    step("−", (self.copies > 1).then(|| self.copies - 1)),
                    text(self.copies.to_string()).font(UI_BOLD).size(14).width(40).center(),
                    step("+", (self.copies < batch::MAX_LABELS).then(|| self.copies + 1)),
                ]
                .align_y(Alignment::Center),
            )
            .into()
    }

    fn text_field(&self, line: usize, placeholder: &str) -> Element<'_, Message> {
        let value = &self.fields[line];
        let input = text_input(placeholder, value)
            .id(FIELD_IDS[line])
            .size(18)
            .on_input(move |v| Message::Edit(Edit::Field(line, v)))
            .on_submit(Message::Print)
            .padding(12)
            .style(theme::input);
        // A different known cursor makes the field report when it takes over the focus.
        let known = if self.cursor.0 == line { self.cursor.1.clone() } else { usize::MAX..usize::MAX };
        field::tracked(input, value, known, move |range| Message::Cursor(line, range))
    }

    /// What the folded advanced options are currently set to.
    fn style_summary(&self) -> String {
        let l = &self.label;
        let mut parts = Vec::new();
        if l.mode == Mode::Text {
            parts.push(l.font_family.label().to_string());
            let flags = [(l.bold, "Bold"), (l.underline, "Underline"), (l.outline, "Outline"), (l.invert, "Invert"), (l.date, "Date")];
            parts.extend(flags.iter().filter(|(on, _)| *on).map(|(_, name)| name.to_string()));
            if l.frame != Frame::None {
                parts.push(format!("{} frame", l.frame.label()));
            }
        }
        parts.push(format!("{} tape", l.tape.label()));
        parts.join(" · ")
    }

    /// Typography, frame, layout and tape colour: everything a quick label does not need.
    fn advanced<'a>(&'a self, mut sections: Column<'a, Message>) -> Column<'a, Message> {
        let l = &self.label;
        let edit = Message::Edit;
        if l.mode == Mode::Text {
            let families = pick_list(FontFamily::ALL, Some(l.font_family), move |f| edit(Edit::Family(f))).padding([9, 12]).width(Length::Fill).text_size(14).style(theme::dropdown);
            let styles = row![
                toggle_chip("bold", "Bold", l.bold, edit(Edit::Bold)),
                toggle_chip("underline", "Underline", l.underline, edit(Edit::Underline)),
                toggle_chip("pen", "Outline", l.outline, edit(Edit::Outline)),
                toggle_chip("contrast", "Invert", l.invert, edit(Edit::Invert)),
            ]
            .spacing(6);
            let aligns = segmented(
                &[(Align::Left, "", "align_left"), (Align::Center, "", "align_center"), (Align::Right, "", "align_right")],
                l.align,
                move |a| edit(Edit::Align(a)),
            );
            sections = sections.push(section("Typography", column![families, styles, aligns].spacing(10)));

            let frames = Row::with_children(Frame::ALL.iter().map(|&f| {
                button(text(f.label()).size(12)).padding([6, 10]).style(theme::chip(l.frame == f)).on_press(edit(Edit::Frame(f))).into()
            }))
            .spacing(6)
            .wrap()
            .vertical_spacing(6);
            sections = sections.push(section("Frame", frames));
        }

        let mut layout = Column::new().spacing(12);
        if l.mode == Mode::Text {
            layout = layout
                .push(labeled_toggle("Add today's date", l.date, move |v| edit(Edit::Date(v))))
                .push(row![text("Margins").size(14).width(Length::Fill), text(l.padding.to_string()).size(13).font(UI_BOLD)])
                .push(slider(0..=MAX_PADDING, l.padding, move |v| edit(Edit::Padding(v))));
        }
        layout = layout
            .push(text("Stretch").size(14))
            .push(segmented(&[(1u8, "×1", ""), (2, "×2", ""), (3, "×3", ""), (4, "×4", "")], self.stored.stretch, Message::Stretch))
            .push(hint("Higher values make the label longer and the letters wider."));
        sections = sections.push(section("Layout", layout));

        let tapes = Row::with_children(Tape::ALL.iter().map(|&t| {
            let colors = render::tape_colors(t);
            let fill = Background::Color(Color::from_rgb8(colors.paper[0], colors.paper[1], colors.paper[2]));
            tooltip(
                button(space()).width(30).height(30).style(theme::swatch(fill, l.tape == t)).on_press(edit(Edit::Tape(t))),
                container(text(t.label()).size(12)).padding([4, 8]).style(theme::card),
                tooltip::Position::Bottom,
            )
            .into()
        }))
        .spacing(10);
        sections.push(section("Tape colour", column![tapes, hint("Only changes the preview; the cassette decides the colour.")].spacing(8)))
    }

    /// An icon used in this label: click to place it at the cursor, × to remove it.
    fn custom_icon_chip(&self, index: usize) -> Element<'_, Message> {
        let source = &self.label.custom_icon_svgs[index];
        let (thumb, place): (Element<Message>, _) = if self.icons[index].is_some() {
            let handle = svg::Handle::from_memory(source.clone().into_bytes());
            (svg(handle).width(20).height(20).into(), Some(Message::Edit(Edit::InsertSvg(source.clone()))))
        } else {
            (theme::icon("alert", 16.0, DANGER).into(), None)
        };
        let tip = match (&place, self.is_inline(index)) {
            (None, _) => "This SVG cannot be displayed".to_string(),
            (_, true) => format!("Insert again at the cursor, or type [SVG {}]", index + 1),
            (_, false) => "Stands large in front of the text; click to move it to the cursor".to_string(),
        };
        let chip = container(
            row![
                button(thumb).padding([5, 7]).style(theme::ghost).on_press_maybe(place),
                button(theme::icon("x", 13.0, MUTED)).padding(5).style(theme::ghost).on_press(Message::Edit(Edit::RemoveSvg(index))),
            ]
            .align_y(Alignment::Center),
        )
        .style(|_| container::Style {
            background: Some(Color::WHITE.into()),
            border: iced::border::color(LINE).width(1).rounded(10),
            ..Default::default()
        });
        tooltip(chip, container(text(tip).size(12)).padding([4, 8]).style(theme::card), tooltip::Position::Bottom).into()
    }

    fn workspace(&self) -> Element<'_, Message> {
        let mm = render::printed_length_mm(self.label_width, self.stored.stretch as usize);
        let heading = row![
            text("Preview").font(UI_BOLD).size(15),
            space().width(Length::Fill),
            text(format!("≈ {mm} mm long  ·  12 mm tape")).size(13).color(MUTED),
        ]
        .align_y(Alignment::Center);

        let tape = container(
            image(self.preview.clone())
                .filter_method(image::FilterMethod::Nearest)
                .content_fit(ContentFit::ScaleDown),
        )
        .style(theme::tape_shadow);
        let stage = container(tape).center(Length::Fill).padding(32).style(theme::desk);

        let mut main = column![heading, stage].spacing(14).height(Length::Fill);

        if !self.stored.history.is_empty() {
            let chips = Row::with_children(self.stored.history.iter().zip(&self.history_names).map(|(l, name)| {
                button(text(name).size(12)).padding([6, 12]).style(theme::chip(false)).on_press(Message::Edit(Edit::Replace(l.clone()))).into()
            }))
            .spacing(6)
            .wrap()
            .vertical_spacing(6);
            main = main.push(column![row![theme::icon("history", 14.0, MUTED), text("Recently printed").size(13).color(MUTED)].spacing(6), chips].spacing(8));
        }

        main = main.push(self.print_bar());
        container(main).width(Length::Fill).height(Length::Fill).into()
    }

    fn print_bar(&self) -> Element<'_, Message> {
        let note = |message: String, tint| -> Element<Message> { text(message).size(13).color(tint).into() };
        let series = self.job.as_ref().filter(|job| job.total > 1);
        let nth = series.map_or(String::new(), |job| format!("Label {} of {} · ", (job.done + 1).min(job.total), job.total));
        let status = match (self.printing, self.obstacle(), &self.link, &self.stored.printer) {
            (Some(Stage::Connecting), ..) => note(format!("{nth}Connecting to the printer…"), TEXT),
            (Some(Stage::Sending { sent, total }), ..) => column![
                text(format!("{nth}Sending the label…")).size(13),
                progress_bar(0.0..=total.max(1) as f32, sent as f32).girth(6).style(theme::progress),
            ]
            .spacing(8)
            .into(),
            (Some(Stage::Printing), ..) => note(format!("{nth}Printing… keep the printer switched on."), TEXT),
            (None, Some(obstacle), ..) => note(obstacle.into(), if self.blank && self.plan.is_ok() { MUTED } else { WARNING }),
            (None, None, Link::Online(d), _) => row![theme::icon("bt_on", 16.0, ACCENT), note(format!("Ready · {}", d.display_name()), MUTED)]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
            (None, None, Link::Connecting(_), _) => note("Connecting to your printer…".into(), MUTED),
            (None, None, Link::Offline, Some(_)) => note("Printer on standby. Make sure it is switched on; Print connects by itself.".into(), MUTED),
            (None, None, Link::Offline, None) => note("No printer yet. Print helps you connect one.".into(), MUTED),
        };
        let print = button(
            row![theme::icon("printer", 18.0, theme::BG), text(match (self.printing, self.label_count()) {
                (Some(_), _) => "Printing…".into(),
                (None, 2..) => format!("Print {}", self.label_count()),
                (None, _) => "Print".to_string(),
            }).font(UI_BOLD).size(15)].spacing(10).align_y(Alignment::Center),
        )
        .padding([12, 28])
        .style(theme::primary)
        .on_press_maybe((self.printing.is_none() && self.obstacle().is_none()).then_some(Message::Print));

        let stop = series.map(|job| {
            button(text(if job.stopping { "Stopping…" } else { "Stop" }).size(14))
                .padding([12, 18])
                .style(theme::chip(false))
                .on_press_maybe((!job.stopping).then_some(Message::StopPrinting))
        });
        container(row![container(status).width(Length::Fill)].push(stop).push(print).spacing(16).align_y(Alignment::Center))
            .padding([14, 18])
            .style(theme::panel)
            .into()
    }

    fn printers_dialog(&self) -> Element<'_, Message> {
        let mut body = Column::new().spacing(10);
        if let Some(saved) = &self.stored.printer {
            let small = |label, message| button(text(label).size(13)).padding([7, 12]).style(theme::chip(false)).on_press_maybe(message);
            let idle = self.printing.is_none();
            let (icon, tint, state) = match &self.link {
                Link::Online(_) => ("bt_on", ACCENT, "Connected"),
                Link::Connecting(_) => ("bt_search", WARNING, "Connecting…"),
                Link::Offline => ("bluetooth", MUTED, "On standby, connects when you print"),
            };
            let mut card = row![
                theme::icon(icon, 18.0, tint),
                column![text(ble::display_name(&saved.name)).font(UI_BOLD), text(state).size(12).color(MUTED)].width(Length::Fill),
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            if matches!(self.link, Link::Offline) {
                let device = Device { address: saved.address.clone(), name: saved.name.clone(), rssi: None };
                card = card.push(small("Connect", idle.then_some(Message::Connect(device))));
            }
            card = card.push(small("Forget", idle.then_some(Message::Forget)));
            body = body.push(container(card).padding(12).style(theme::panel));
        }
        match &self.scan {
            Scan::Idle | Scan::Running => {
                body = body.push(
                    row![theme::icon("bt_search", 18.0, ACCENT), text("Looking for printers nearby… is yours switched on?").color(MUTED)].spacing(10).align_y(Alignment::Center),
                )
            }
            Scan::Done(Err(e)) => body = body.push(text(e).color(DANGER)),
            Scan::Done(Ok(found)) if found.is_empty() => {
                body = body.push(
                    column![
                        text(if matches!(self.link, Link::Online(_)) { "No other printers nearby." } else { "No LetraTag found" }).font(UI_BOLD),
                        hint("1.  Switch the printer on; its light should blink."),
                        hint("2.  Put it within a few metres of this computer."),
                        hint("3.  Close the DYMO app on your phone. Only one device can connect at a time."),
                    ]
                    .spacing(6),
                )
            }
            Scan::Done(Ok(found)) => {
                let online = |d: &Device| matches!(&self.link, Link::Online(on) if on.address == d.address);
                for device in found.iter().filter(|d| !online(d)) {
                    let connecting = matches!(&self.link, Link::Connecting(a) if *a == device.address);
                    let signal = match device.rssi {
                        Some(-65..) => "Strong signal",
                        Some(-80..) => "Good signal",
                        Some(_) => "Weak signal, move closer",
                        None => "",
                    };
                    body = body.push(
                        button(
                            row![
                                theme::icon("printer", 18.0, TEXT),
                                column![text(device.display_name()).font(UI_BOLD), text(&device.address).size(12).color(MUTED)].width(Length::Fill),
                                text(if connecting { "Connecting…" } else { signal }).size(12).color(MUTED),
                            ]
                            .spacing(12)
                            .align_y(Alignment::Center),
                        )
                        .padding(12)
                        .width(Length::Fill)
                        .style(theme::chip(false))
                        .on_press_maybe((!connecting && self.printing.is_none()).then(|| Message::Connect(device.clone()))),
                    );
                }
            }
        }
        let scan = button(row![theme::icon("refresh", 15.0, TEXT), text("Scan again").size(13)].spacing(8))
            .padding([8, 14])
            .style(theme::chip(false))
            .on_press_maybe((!matches!(self.scan, Scan::Running)).then_some(Message::Scan));
        dialog("Printer", body.push(row![space().width(Length::Fill), scan]), 480)
    }

    fn settings_dialog(&self) -> Element<'_, Message> {
        let s = &self.stored;
        let body = column![
            setting(
                "Scan duration",
                "How long to look for printers.",
                row![slider(2..=30u8, s.scan_seconds, Message::ScanSeconds).width(160), text(format!("{} s", s.scan_seconds)).size(13)]
                    .spacing(10)
                    .align_y(Alignment::Center),
            ),
            setting(
                "Strict address check",
                "Only list printers with a known LetraTag hardware address.",
                toggler(s.ensure_mac).on_toggle(Message::EnsureMac),
            ),
        ]
        .spacing(18);
        dialog("Settings", body, 520)
    }

    fn library_dialog(&self) -> Element<'_, Message> {
        const ALL: &str = "All packs";
        let names: Vec<&'static str> = std::iter::once(ALL).chain(PACKS.iter().map(|p| p.name)).collect();
        let selected = self.library_pack.map_or(ALL, |i| PACKS[i].name);
        let controls = row![
            text_input("Search, e.g. heart, kitchen, wifi…", &self.library_query)
                .id("library-search")
                .on_input(Message::LibraryQuery)
                .on_submit_maybe(self.library_hits.first().map(|hit| Message::Edit(Edit::InsertSvg(hit.svg.to_owned()))))
                .padding(10)
                .style(theme::input),
            pick_list(names, Some(selected), |name| Message::LibraryPack(PACKS.iter().position(|p| p.name == name))).padding([10, 12]).width(200).text_size(14).style(theme::dropdown),
        ]
        .spacing(10);
        let grid = Row::with_children(self.library_hits.iter().map(|hit| {
            tooltip(
                button(svg(hit.handle.clone()).width(30).height(30))
                    .padding(10)
                    .style(|_, status| {
                        let mut s = theme::chip(false)(&theme::theme(), status);
                        s.background = Some(if status == button::Status::Hovered { Color::from_rgb8(0xc9, 0xf3, 0xe9) } else { Color::WHITE }.into());
                        s
                    })
                    .on_press(Message::Edit(Edit::InsertSvg(hit.svg.to_owned()))),
                container(text(hit.name).size(12)).padding([4, 8]).style(theme::card),
                tooltip::Position::Top,
            )
            .into()
        }))
        .spacing(8)
        .wrap()
        .vertical_spacing(8);
        let grid: Element<Message> =
            if self.library_hits.is_empty() { hint("No icon with that name. Try a shorter or different English word.").into() } else { grid.into() };
        let footer = hint(match self.library_hits.len() {
            LIBRARY_LIMIT.. => "Click an icon to place it at the cursor. Search to see more.",
            _ => "Click an icon to place it at the cursor.",
        });
        dialog("Insert icon", column![controls, scrollable(grid).width(Length::Fill).height(380).spacing(4), footer].spacing(14), 720)
    }

    fn emoji_dialog(&self) -> Element<'_, Message> {
        let grid = Row::with_children(label::SYMBOLS.iter().chain(label::EMOJIS).map(|&e| {
            button(text(e).size(20).center()).width(40).height(40).padding(0).style(theme::ghost).on_press(Message::Edit(Edit::Insert(e.into()))).into()
        }))
        .spacing(4)
        .wrap()
        .vertical_spacing(4);
        dialog("Insert emoji or symbol", column![scrollable(grid).width(Length::Fill).height(320).spacing(4), hint("Click one to place it at the cursor.")].spacing(12), 520)
    }

    fn toast_view<'a>(&self, toast: &'a Toast) -> Element<'a, Message> {
        let tone = toast.tone;
        container(
            row![
                theme::icon(toast.icon, 20.0, tone),
                column![text(&toast.title).font(UI_BOLD), text(&toast.detail).size(13).color(MUTED)].spacing(2).width(Length::Fill),
            ]
            .push(toast.undo.as_ref().map(|_| button(text("Undo").font(UI_BOLD).size(13).color(ACCENT)).padding([6, 10]).style(theme::ghost).on_press(Message::Undo)))
            .push(button(theme::icon("x", 14.0, MUTED)).padding(6).style(theme::ghost).on_press(Message::DismissToast(toast.id)))
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .padding([14, 16])
        .width(380)
        .style(move |t| {
            let mut style = theme::card(t);
            style.border = iced::border::color(Color { a: 0.5, ..tone }).width(1).rounded(14);
            style
        })
        .into()
    }
}

// ───────────────────────────── building blocks ─────────────────────────────

fn section<'a>(title: &'a str, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    column![text(title.to_uppercase()).size(11).font(UI_BOLD).color(MUTED), content.into()].spacing(10).into()
}

fn hint<'a>(message: &str) -> iced::widget::Text<'a> {
    text(message.to_owned()).size(12).color(MUTED)
}

fn labeled_toggle<'a>(label: &'a str, value: bool, on: impl Fn(bool) -> Message + 'a) -> Element<'a, Message> {
    row![text(label).size(14).width(Length::Fill), toggler(value).on_toggle(on)].align_y(Alignment::Center).into()
}

fn icon_button<'a>(icon: &str, tip: &'a str, message: Message) -> Element<'a, Message> {
    tooltip(
        button(theme::icon(icon, 18.0, TEXT)).padding(8).style(theme::ghost).on_press(message),
        container(text(tip).size(12)).padding([4, 8]).style(theme::card),
        tooltip::Position::Bottom,
    )
    .into()
}

fn toggle_chip<'a>(icon: &str, tip: &'a str, on: bool, message: Message) -> Element<'a, Message> {
    tooltip(
        button(container(theme::icon(icon, 16.0, if on { ACCENT } else { TEXT })).center_x(Length::Fill))
            .width(Length::Fill)
            .padding([9, 0])
            .style(theme::chip(on))
            .on_press(message),
        container(text(tip).size(12)).padding([4, 8]).style(theme::card),
        tooltip::Position::Top,
    )
    .into()
}

fn action_chip<'a>(icon: &str, label: &'a str, message: Message) -> Element<'a, Message> {
    button(row![theme::icon(icon, 14.0, TEXT), text(label).size(12)].spacing(6).align_y(Alignment::Center))
        .padding([7, 11])
        .style(theme::chip(false))
        .on_press(message)
        .into()
}

/// A segmented control; entries are (value, label, optional icon name).
fn segmented<'a, T: Copy + PartialEq + 'a>(options: &[(T, &'a str, &str)], selected: T, on: impl Fn(T) -> Message) -> Element<'a, Message> {
    let segments = Row::with_children(options.iter().map(|&(value, label, icon)| {
        let active = value == selected;
        let tint = if active { TEXT } else { MUTED };
        let mut content = Row::new().spacing(6).align_y(Alignment::Center);
        if !icon.is_empty() {
            content = content.push(theme::icon(icon, 15.0, tint));
        }
        if !label.is_empty() {
            content = content.push(text(label).size(13).color(tint));
        }
        button(container(content).center_x(Length::Fill)).width(Length::Fill).padding([7, 4]).style(theme::segment(active)).on_press(on(value)).into()
    }))
    .spacing(2);
    container(segments).padding(3).style(theme::segmented).into()
}

fn setting<'a>(title: &'a str, detail: &'a str, control: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    row![column![text(title).font(UI_BOLD).size(14), text(detail).size(12).color(MUTED)].spacing(2).width(Length::Fill), control.into()]
        .spacing(16)
        .align_y(Alignment::Center)
        .into()
}

fn dialog<'a>(title: &'a str, body: impl Into<Element<'a, Message>>, width: u32) -> Element<'a, Message> {
    let head = row![
        text(title).font(UI_BOLD).size(18).width(Length::Fill),
        button(theme::icon("x", 16.0, MUTED)).padding(6).style(theme::ghost).on_press(Message::Show(None)),
    ]
    .align_y(Alignment::Center);
    container(column![head, rule::horizontal(1).style(|_| rule::Style { color: LINE, radius: 0.into(), fill_mode: rule::FillMode::Full, snap: true }), body.into()].spacing(16))
        .padding(22)
        .width(width as f32)
        .style(theme::card)
        .into()
}

fn insert_button<'a>(icon: &str, label: &'a str, tip: &'a str, message: Message) -> Element<'a, Message> {
    tooltip(
        button(
            container(row![theme::icon(icon, 15.0, TEXT), text(label).size(13)].spacing(7).align_y(Alignment::Center)).center_x(Length::Fill),
        )
        .width(Length::Fill)
        .padding([9, 4])
        .style(theme::chip(false))
        .on_press(message),
        container(text(tip).size(12)).padding([4, 8]).style(theme::card),
        tooltip::Position::Bottom,
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_test::simulator::Simulator;

    const DOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><rect width="2" height="2"/></svg>"#;
    const ADDRESS: &str = "DC:54:75:12:1A:2B";

    fn app() -> App {
        App::new(Stored::default())
    }

    fn device() -> Device {
        Device { address: ADDRESS.into(), name: "Letratag DC5475121A2B".into(), rssi: Some(-50) }
    }

    fn send(app: &mut App, message: Message) {
        let _ = app.update(message);
    }

    fn ui(app: &App) -> Simulator<'_, Message> {
        let settings = iced::Settings {
            default_font: theme::UI_FONT,
            fonts: [include_bytes!("../assets/fonts/grotesk-regular.ttf").as_slice(), include_bytes!("../assets/fonts/grotesk-bold.ttf")]
                .into_iter()
                .chain(crate::fonts::EMBEDDED_FALLBACKS.iter().copied())
                .map(Into::into)
                .collect(),
            ..Default::default()
        };
        Simulator::with_size(settings, iced::Size::new(1320.0, 860.0), app.view())
    }

    /// Performs UI actions and feeds the resulting messages back, like the runtime does.
    fn act(app: &mut App, actions: impl FnOnce(&mut Simulator<'_, Message>)) {
        let messages: Vec<Message> = {
            let mut ui = ui(app);
            actions(&mut ui);
            ui.into_messages().collect()
        };
        for message in messages {
            send(app, message);
        }
    }

    #[test]
    fn icons_land_at_the_cursor() {
        let mut app = app();
        send(&mut app, Message::Edit(Edit::Field(0, "Salt Pepper".into())));
        act(&mut app, |ui| {
            ui.click(iced::widget::Id::new("line1")).unwrap();
            ui.tap_key(key::Named::Home);
            ui.tap_key(key::Named::ArrowRight);
        });
        assert_eq!(app.cursor, (0, 1..1));
        send(&mut app, Message::Edit(Edit::InsertSvg(DOT.into())));
        assert_eq!(app.label.line1, "S[SVG 1]alt Pepper");
        assert_eq!(app.cursor, (0, 2..2));

        send(&mut app, Message::Edit(Edit::RemoveSvg(0)));
        assert_eq!((app.label.line1.as_str(), app.label.custom_icon_svgs.len()), ("Salt Pepper", 0));
    }

    #[test]
    fn typing_a_token_by_hand_places_the_icon() {
        let mut app = app();
        send(&mut app, Message::Edit(Edit::InsertSvg(DOT.into())));
        let typed = format!("{}A[SVG 1]B", app.fields[0]);
        send(&mut app, Message::Edit(Edit::Field(0, typed)));
        assert_eq!(app.label.line1, "[SVG 1]A[SVG 1]B");
        assert_eq!(app.cursor, (0, 3..3));
    }

    #[test]
    fn leading_icon_can_be_removed_without_touching_inline_ones() {
        let other = DOT.replace("2 2", "4 4");
        let label = Label { line1: "A[SVG 2]".into(), custom_icon_svgs: vec![DOT.into(), other.clone()], ..Label::default() };
        let mut app = app();
        send(&mut app, Message::Edit(Edit::Replace(label)));
        send(&mut app, Message::Edit(Edit::RemoveSvg(0)));
        assert_eq!((app.label.line1.as_str(), &app.label.custom_icon_svgs), ("A[SVG 1]", &vec![other]));
    }

    #[test]
    fn typography_stays_folded_until_asked_for() {
        let mut app = app();
        assert!(ui(&app).find("TYPOGRAPHY").is_err());
        act(&mut app, |ui| drop(ui.click("Advanced options").unwrap()));
        assert!(app.stored.advanced);
        assert!(ui(&app).find("TYPOGRAPHY").is_ok());
    }

    #[test]
    fn blank_labels_are_not_printed() {
        let mut app = app();
        app.link = Link::Online(device());
        send(&mut app, Message::Print);
        assert!(app.printing.is_none());
        send(&mut app, Message::Edit(Edit::Field(0, "Tea".into())));
        send(&mut app, Message::Print);
        assert!(app.printing.is_some());
    }

    #[test]
    fn a_sleeping_printer_is_remembered_and_used() {
        let mut app = app();
        send(&mut app, Message::Edit(Edit::Field(0, "Tea".into())));
        app.link = Link::Connecting(ADDRESS.into());
        send(&mut app, Message::Connected(Ok(device())));
        send(&mut app, Message::LinkLost);
        assert!(matches!(app.link, Link::Offline));
        send(&mut app, Message::Print);
        assert!(app.printing.is_some() && app.overlay.is_none());

        send(&mut app, Message::Printing(PrintEvent::Connected(device())));
        // A dropped link during the job is the job's business.
        send(&mut app, Message::LinkLost);
        assert!(matches!(app.link, Link::Online(_)));
        send(&mut app, Message::Printing(PrintEvent::Done(Ok(PrintResult::Success))));
        assert_eq!(app.history_names, ["Tea"]);
    }

    #[test]
    fn a_cancelled_connection_stays_cancelled() {
        let mut app = app();
        send(&mut app, Message::Connected(Ok(device())));
        assert!(matches!(app.link, Link::Offline) && app.stored.printer.is_none());
    }

    /// `TAPECRAFT_SHOTS=dir cargo test screenshots -- --ignored` writes PNGs of the main views.
    #[test]
    #[ignore]
    fn screenshots() {
        let dir = std::path::PathBuf::from(std::env::var("TAPECRAFT_SHOTS").expect("TAPECRAFT_SHOTS"));
        let shot = |app: &App, name: &str| {
            assert!(ui(app).snapshot(&theme::theme()).unwrap().matches_image(dir.join(name)).unwrap());
        };
        let mut app = app();
        shot(&app, "empty");
        send(&mut app, Message::Edit(Edit::Field(0, "Tea  Coffee ".into())));
        app.cursor = (0, 4..4);
        let heart = library::search(None, "heart", 1)[0];
        let coffee = library::search(None, "coffee", 1)[0];
        send(&mut app, Message::Edit(Edit::InsertSvg(heart.svg.clone())));
        app.cursor_to_end(0);
        send(&mut app, Message::Edit(Edit::InsertSvg(coffee.svg.clone())));
        app.stored.printer = Some(SavedPrinter { address: ADDRESS.into(), name: device().name });
        app.link = Link::Online(device());
        send(&mut app, Message::Printing(PrintEvent::Done(Ok(PrintResult::Success))));
        shot(&app, "simple");
        app.toast = None;
        app.stored.advanced = true;
        shot(&app, "advanced");
        app.link = Link::Offline;
        app.scan = Scan::Done(Ok(vec![]));
        app.overlay = Some(Overlay::Printers);
        shot(&app, "printers");
        send(&mut app, Message::Show(Some(Overlay::Library)));
        send(&mut app, Message::LibraryQuery("house".into()));
        shot(&app, "library");
        app.overlay = Some(Overlay::Emoji);
        shot(&app, "emoji");
    }

    fn finish_label(app: &mut App) {
        send(app, Message::Printing(PrintEvent::Done(Ok(PrintResult::Success))));
    }

    #[test]
    fn a_series_prints_label_by_label() {
        let mut app = app();
        app.link = Link::Online(device());
        send(&mut app, Message::Edit(Edit::Field(0, "Cable {1}".into())));
        send(&mut app, Message::Series(Series::Numbers));
        send(&mut app, Message::Number(1, "3".into()));
        send(&mut app, Message::Copies(2));
        assert_eq!(app.label_count(), 6);
        send(&mut app, Message::Print);
        for done in 1..6 {
            finish_label(&mut app);
            assert!(app.printing.is_some() && app.job.as_ref().unwrap().done == done);
        }
        finish_label(&mut app);
        assert!(app.printing.is_none() && app.job.is_none());
        assert_eq!(app.toast.as_ref().unwrap().title, "Printed 6 labels");
        assert_eq!(app.stored.history[0].line1, "Cable {1}");
    }

    #[test]
    fn a_series_stops_on_request_and_on_problems() {
        let mut app = app();
        app.link = Link::Online(device());
        send(&mut app, Message::Edit(Edit::Field(0, "Tea".into())));
        send(&mut app, Message::Copies(5));
        send(&mut app, Message::Print);
        finish_label(&mut app);
        send(&mut app, Message::StopPrinting);
        finish_label(&mut app);
        assert!(app.printing.is_none());
        assert_eq!(app.toast.as_ref().unwrap().detail, "2 of 5 labels were printed.");

        send(&mut app, Message::Print);
        send(&mut app, Message::Printing(PrintEvent::Done(Ok(PrintResult::NoCassette))));
        assert!(app.printing.is_none() && app.toast.as_ref().unwrap().detail.contains("0 of 5"));
    }

    #[test]
    fn an_unusable_series_cannot_be_printed() {
        let mut app = app();
        app.link = Link::Online(device());
        send(&mut app, Message::Edit(Edit::Field(0, "Tea".into())));
        send(&mut app, Message::Series(Series::Numbers));
        assert!(app.obstacle().unwrap().contains("{1}"));
        send(&mut app, Message::Print);
        assert!(app.printing.is_none());
        send(&mut app, Message::Edit(Edit::Insert("{1}".into())));
        assert!(app.obstacle().is_none());
        send(&mut app, Message::Series(Series::List));
        send(&mut app, Message::ListOpened(Some("a\nb".into())));
        assert_eq!(app.label_count(), 2);
    }

    #[test]
    fn replacing_a_label_can_be_undone() {
        let mut app = app();
        send(&mut app, Message::Edit(Edit::Field(0, "My work".into())));
        send(&mut app, Message::Edit(Edit::Template(0)));
        assert_ne!(app.label.line1, "My work");
        send(&mut app, Message::Undo);
        assert_eq!(app.label.line1, "My work");
        assert!(app.toast.is_none());
    }

    #[test]
    fn favorites_are_named_replaced_and_restored() {
        let mut app = app();
        for text in ["One", "Two"] {
            send(&mut app, Message::Edit(Edit::Field(0, text.into())));
            send(&mut app, Message::Naming(Some(" Box ".into())));
            send(&mut app, Message::SaveFavorite);
        }
        assert!(app.naming.is_none());
        assert_eq!(app.stored.favorites.len(), 1);
        assert_eq!((app.stored.favorites[0].name.as_str(), app.stored.favorites[0].label.line1.as_str()), ("Box", "Two"));
        send(&mut app, Message::RemoveFavorite(0));
        assert!(app.stored.favorites.is_empty());
        send(&mut app, Message::Undo);
        assert_eq!(app.stored.favorites.len(), 1);
    }

    #[test]
    fn barcodes_warn_about_dropped_characters() {
        let mut app = app();
        send(&mut app, Message::Edit(Edit::Mode(Mode::Barcode)));
        send(&mut app, Message::Edit(Edit::Barcode("Müller".into())));
        assert!(app.warning.as_ref().unwrap().contains('ü') && app.obstacle().is_none());
        send(&mut app, Message::Edit(Edit::Mode(Mode::Qr)));
        assert!(app.warning.is_none() && app.obstacle().is_none());
        send(&mut app, Message::Edit(Edit::Barcode("x".repeat(18))));
        assert!(app.obstacle().is_some());
    }

    #[test]
    fn a_copied_link_opens_the_same_label() {
        let mut app = app();
        send(&mut app, Message::Edit(Edit::Field(0, "Mine".into())));
        let sent = Label { line1: "Yours".into(), ..Label::default() };
        send(&mut app, Message::LinkPasted(Some(format!("Look: {}", crate::share::to_link(&sent).unwrap()))));
        assert_eq!(app.label.line1, "Yours");
        send(&mut app, Message::Undo);
        assert_eq!(app.label.line1, "Mine");
        send(&mut app, Message::LinkPasted(None));
        assert_eq!((app.label.line1.as_str(), app.toast.as_ref().unwrap().title.as_str()), ("Mine", "Could not open the link"));
    }
}
