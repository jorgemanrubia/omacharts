//! Chartbooks and the charts in them, from outside the window.
//!
//! These live as one JSON value in a settings row rather than as rows of
//! their own, because a tree of pane ids and a list of panes that disagree is
//! a window that cannot be rebuilt — so they are written together or not at
//! all.
//!
//! Everything here edits that value as [`serde_json::Value`] rather than
//! through the window's own structs. That is deliberate: the CLI must not
//! drop a field it has not been taught about. Parsing into a struct and
//! writing it back would silently discard anything added since, and the field
//! it discarded would be somebody's layout.

use serde_json::{json, Map, Value};

use crate::store::Store;

use super::{Fault, EXIT_ERROR, EXIT_NOT_FOUND};

thread_local! {
    /// The window the command running now acts on, when something said
    /// which: see [`aim`].
    static TARGET: std::cell::Cell<Option<crate::windows::Id>> = const { std::cell::Cell::new(None) };
    /// The windows a command changed besides the one it acted on, by a link
    /// group or a template reaching them: see [`take_reached`].
    static REACHED: std::cell::RefCell<Vec<crate::windows::Id>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The windows the commands run since the last call changed besides the
/// one each acted on, once each, forgetting them: the ones an open window
/// has to tell to read themselves again.
pub fn take_reached() -> Vec<crate::windows::Id> {
    REACHED.with(|reached| std::mem::take(&mut *reached.borrow_mut()))
}

fn reach(id: crate::windows::Id) {
    REACHED.with(|reached| {
        let mut reached = reached.borrow_mut();
        if !reached.contains(&id) {
            reached.push(id);
        }
    });
}

/// Point the command about to run at window `id`, or with `None` at the one
/// used last, and say what it was pointed at before, to be put back.
pub fn aim(id: Option<crate::windows::Id>) -> Option<crate::windows::Id> {
    TARGET.with(|target| target.replace(id))
}

/// The window the command running now acts on: the one it was pointed at,
/// otherwise the one used last, otherwise the first there will be.
pub fn target(store: &Store) -> crate::windows::Id {
    TARGET.with(|target| target.get()).or_else(|| crate::windows::last_used(store)).unwrap_or(1)
}

/// The arrangement of one window's charts: see [`crate::windows`].
pub struct Workspace {
    pub value: Value,
    /// Whose: where it was read from, and is written back to.
    pub window: crate::windows::Id,
    /// What has to reach every other window when this one is written: the
    /// link groups moved, by what to. Templates need nothing kept here: they
    /// are read from where they are stored as this is written.
    moved: Vec<(omacharts_engine::LinkGroup, String, Option<String>)>,
}

impl Workspace {
    /// Read what the window the command acts on last wrote, or an empty
    /// arrangement.
    ///
    /// The list of windows is read once, for which window and for what it
    /// wrote: this is on the way to a launch's first chart, and on every
    /// command's.
    pub fn load(store: &Store) -> Workspace {
        let all = crate::windows::entries(store);
        let window = TARGET.with(|target| target.get()).or_else(|| crate::windows::last_used_of(store, &all)).unwrap_or(1);
        Workspace::read_from(all, window)
    }

    /// Read what window `window` last wrote, or an empty arrangement.
    pub fn load_of(store: &Store, window: crate::windows::Id) -> Workspace {
        Workspace::read_from(crate::windows::entries(store), window)
    }

    fn read_from(all: Vec<Value>, window: crate::windows::Id) -> Workspace {
        let mut value = all
            .into_iter()
            .find(|entry| entry["id"].as_u64() == Some(window))
            .map(|mut entry| entry["workspace"].take())
            .filter(|value| value.get("books").is_some_and(Value::is_array))
            .unwrap_or_else(|| json!({ "books": [], "active": 0 }));
        // A chart still written with the single link of the oldest layouts
        // is carried over the way the window carries it, so both read the
        // same row the same way.
        crate::links::upgrade(&mut value);
        Workspace::of(value, window)
    }

    /// An arrangement held as `value`, as window `window`'s.
    pub fn of(value: Value, window: crate::windows::Id) -> Workspace {
        Workspace { value, window, moved: Vec::new() }
    }

    /// Write it down, and carry what reaches past it into every other
    /// window: a link group moved, a chart template's studies, a change to a
    /// chartbook template.
    pub fn save(&mut self, store: &Store) {
        let carried = self.carry_book_templates(store);
        crate::windows::set_workspace(store, self.window, self.value.clone());
        self.reach_the_others(store, &carried);
    }

    /// Every other window written down, brought in line with what this one
    /// changed, and each that changed written and remembered for an open
    /// window to read again ([`take_reached`]).
    ///
    /// Group moves are the ones this command made. Chart templates are read
    /// as they are stored: a chart on one holds the template's studies, so a
    /// chart whose copy differs is put right, and one whose template has gone
    /// keeps what it showed as its own, as the window does. Chartbook
    /// templates follow the change this command carried into them.
    /// How many charts in every other window written down are on a chart
    /// template: what a change to it reaches besides this window's.
    pub fn on_template_elsewhere(&self, store: &Store, template: u32) -> usize {
        crate::windows::entries(store)
            .iter()
            .filter(|entry| entry["id"].as_u64().is_some_and(|id| id != self.window))
            .filter_map(|entry| entry.get("workspace").cloned())
            .map(|value| {
                let mut other = Workspace::of(value, 0);
                crate::links::charts_mut(other.books_mut()).filter(|(_, pane)| pane["template"].as_u64() == Some(u64::from(template))).count()
            })
            .sum()
    }

    fn reach_the_others(&mut self, store: &Store, carried: &[crate::book_templates::Carried]) {
        let others: Vec<crate::windows::Id> = crate::windows::entries(store)
            .iter()
            .filter_map(|entry| entry["id"].as_u64())
            .filter(|id| *id != self.window)
            .collect();
        if others.is_empty() {
            return;
        }
        let templates = crate::templates::all(store);
        let books_held: Vec<u32> = crate::book_templates::all(store).iter().map(|template| template.id).collect();
        for id in others {
            let mut other = Workspace::load_of(store, id);
            let was = other.value.clone();
            for (group, symbol, suffix) in &self.moved {
                crate::links::move_group(crate::links::charts_mut(other.books_mut()), *group, symbol, suffix.as_deref());
            }
            follow_chart_templates(other.books_mut(), &templates);
            // A chartbook template that has gone lets go of its books, which
            // keep what they have.
            for book in other.books_mut() {
                if crate::book_templates::linked(book).is_some_and(|id| !books_held.contains(&id)) {
                    crate::book_templates::set_link(book, None);
                }
            }
            for carried in carried {
                crate::book_templates::follow_carried(store, other.books_mut(), carried);
            }
            if other.value != was {
                crate::windows::set_workspace(store, id, other.value);
                reach(id);
            }
        }
        self.moved.clear();
    }

    /// Carry what a command changed in a chartbook on a chartbook template
    /// into the template, and into every other chartbook on it — what the
    /// window does as it writes its own arrangement down. See
    /// [`crate::book_templates::carry`].
    ///
    /// A workspace with no book on a template stops at the first line, which
    /// is every workspace until somebody saves one.
    fn carry_book_templates(&mut self, store: &Store) -> Vec<crate::book_templates::Carried> {
        use crate::book_templates::{carry_out, leaves, linked};
        let mut carried = Vec::new();
        if !self.books().iter().any(|book| linked(book).is_some()) {
            return carried;
        }
        // What was written before the command, which has not been written
        // over yet: each book as it was, to say how it changed.
        let before: Vec<Value> = crate::windows::workspace_json(store, self.window)
            .and_then(|json| serde_json::from_str::<Value>(&json).ok())
            .and_then(|value| value["books"].as_array().cloned())
            .unwrap_or_default();
        for at in 0..self.books().len() {
            if linked(&self.books()[at]).is_none() {
                continue;
            }
            // By position while the books are the books they were, and by a
            // chart they share when one was added or taken out.
            let now = leaves(&self.books()[at]);
            let was = match before.len() == self.books().len() {
                true => before.get(at).map(leaves),
                false => before.iter().map(leaves).find(|old| old.iter().any(|id| now.contains(id))),
            };
            carried.extend(carry_out(store, self.books_mut(), at, &was.unwrap_or_default()));
        }
        carried
    }

    /// One field, the same on every chart in every book.
    pub fn set_on_every_pane(&mut self, key: &str, value: Value) {
        for book in self.books_mut() {
            if let Some(panes) = book["panes"].as_array_mut() {
                for pane in panes {
                    pane[key] = value.clone();
                }
            }
        }
    }

    /// Every chart in every book, to change.
    pub fn each_pane_mut(&mut self, mut change: impl FnMut(&mut Value)) {
        for book in self.books_mut() {
            if let Some(panes) = book["panes"].as_array_mut() {
                panes.iter_mut().for_each(&mut change);
            }
        }
    }

    pub fn books(&self) -> &[Value] {
        self.value["books"].as_array().map(|b| b.as_slice()).unwrap_or(&[])
    }

    /// The books, to change.
    ///
    /// [`load`](Self::load) only accepts a value whose `books` is an array, and
    /// this puts an empty one back rather than trusting that — a panic here
    /// runs inside the window, where it aborts the process instead of
    /// unwinding, and a command is not worth somebody's arrangement.
    pub fn books_mut(&mut self) -> &mut Vec<Value> {
        if !self.value["books"].is_array() {
            self.value["books"] = json!([]);
        }
        self.value["books"].as_array_mut().expect("just made it an array")
    }

    pub fn active(&self) -> usize {
        self.value["active"].as_u64().unwrap_or(0) as usize
    }

    pub fn set_active(&mut self, index: usize) {
        self.value["active"] = json!(index);
    }

    /// What a book with no name of its own is called.
    ///
    /// By where it sits rather than when it was made, matching the strip: the
    /// names people read have to be the names the CLI answers to.
    pub fn name_of(&self, index: usize) -> String {
        let named = self.books().get(index).and_then(|b| b["name"].as_str()).unwrap_or("");
        match named.is_empty() {
            true => format!("Chartbook {}", index + 1),
            false => named.to_string(),
        }
    }

    /// Resolve `a name, or id:N` to a position in the list.
    pub fn find(&self, selector: &str) -> Result<usize, Fault> {
        if let Some(rest) = selector.strip_prefix("id:") {
            let index: usize = rest
                .parse()
                .map_err(|_| Fault::usage(format!("{selector:?} is not a chartbook id")))?;
            return match index < self.books().len() {
                true => Ok(index),
                false => Err(Fault::new(
                    EXIT_NOT_FOUND,
                    format!("no chartbook with id {index}"),
                )),
            };
        }
        let wanted = selector.to_lowercase();
        let hits: Vec<usize> = (0..self.books().len())
            .filter(|i| self.name_of(*i).to_lowercase() == wanted)
            .collect();
        match hits.as_slice() {
            [one] => Ok(*one),
            [] => Err(Fault::new(
                EXIT_NOT_FOUND,
                format!("no chartbook called {selector:?}"),
            )),
            many => Err(Fault::ambiguous(format!(
                "{} chartbooks are called {selector:?}; use {}",
                many.len(),
                many.iter().map(|i| format!("id:{i}")).collect::<Vec<_>>().join(" or ")
            ))),
        }
    }

    /// The book a command acts on when none was named: the open one.
    pub fn resolve(&self, selector: Option<&str>) -> Result<usize, Fault> {
        match selector {
            Some(name) => self.find(name),
            None if self.books().is_empty() => Err(Fault::new(
                EXIT_NOT_FOUND,
                "there are no chartbooks yet; open the app once, or create one".to_string(),
            )),
            None => Ok(self.active().min(self.books().len() - 1)),
        }
    }

    /// The next pane id nobody is using.
    ///
    /// Across every book, not just the one being changed: a book that is not
    /// on screen still names its panes by the ids it was built with, and two
    /// books sharing an id is the bug that collapsed a layout once already.
    pub fn next_pane(&self) -> u32 {
        self.books()
            .iter()
            .flat_map(|book| book["panes"].as_array().map(|p| p.as_slice()).unwrap_or(&[]))
            .filter_map(|pane| pane["id"].as_u64())
            .max()
            .map(|id| id as u32 + 1)
            .unwrap_or(1)
    }

    pub fn book(&self, index: usize) -> Result<&Value, Fault> {
        self.books().get(index).ok_or_else(|| {
            Fault::new(EXIT_NOT_FOUND, format!("no chartbook at position {index}"))
        })
    }

    /// A book to change, by position.
    ///
    /// A failure rather than an index, because every position here came from
    /// somebody's command and reaching past the end would take the window with
    /// it.
    pub fn book_mut(&mut self, index: usize) -> Result<&mut Value, Fault> {
        let books = self.books_mut();
        match index < books.len() {
            true => Ok(&mut books[index]),
            false => Err(Fault::new(
                EXIT_NOT_FOUND,
                format!("no chartbook at position {index}"),
            )),
        }
    }

    /// Put `symbol` on every chart in `group`, in every book and, as this
    /// is written, in every other window: what a link group moving does to
    /// the stored arrangement. How many charts moved, in every window; one
    /// already on the symbol is not one of them.
    pub fn move_group(
        &mut self,
        store: &Store,
        group: omacharts_engine::LinkGroup,
        symbol: &str,
        suffix: Option<&str>,
    ) -> usize {
        if !group.is_linked() {
            return 0;
        }
        let mut moved = crate::links::move_group(crate::links::charts_mut(self.books_mut()), group, symbol, suffix);
        for entry in crate::windows::entries(store) {
            let Some(id) = entry["id"].as_u64().filter(|id| *id != self.window) else { continue };
            let mut other = Workspace::load_of(store, id);
            moved += crate::links::move_group(crate::links::charts_mut(other.books_mut()), group, symbol, suffix);
        }
        self.moved.push((group, symbol.to_string(), suffix.map(String::from)));
        moved
    }

    /// What `group` shows anywhere: across every book of this window,
    /// leaving out chart `pane` of the book at `at`, and otherwise in any
    /// other window. What a chart joining it takes.
    pub fn group_shows_anywhere(
        &self,
        store: &Store,
        group: omacharts_engine::LinkGroup,
        except: Option<(usize, u32)>,
    ) -> Option<(String, Option<String>)> {
        if !group.is_linked() {
            return None;
        }
        self.group_shows(group, except).or_else(|| self.group_shows_elsewhere(store, group))
    }

    /// What `group` shows in any window but this one.
    pub fn group_shows_elsewhere(
        &self,
        store: &Store,
        group: omacharts_engine::LinkGroup,
    ) -> Option<(String, Option<String>)> {
        if !group.is_linked() {
            return None;
        }
        crate::windows::entries(store)
            .iter()
            .filter_map(|entry| entry["id"].as_u64())
            .filter(|id| *id != self.window)
            .find_map(|id| Workspace::load_of(store, id).group_shows(group, None))
    }

    /// What `group` shows across every book of this window, leaving out
    /// chart `pane` of the book at `at`.
    pub fn group_shows(
        &self,
        group: omacharts_engine::LinkGroup,
        except: Option<(usize, u32)>,
    ) -> Option<(String, Option<String>)> {
        let charts = self.books().iter().enumerate().flat_map(|(at, book)| {
            crate::links::in_book(book).filter(move |(_, pane)| {
                except.is_none_or(|(book, id)| book != at || pane["id"].as_u64() != Some(u64::from(id)))
            })
        });
        crate::links::shown_by(charts, group)
    }

    pub fn push(&mut self, book: Value) -> usize {
        self.books_mut().push(book);
        self.books().len() - 1
    }

    /// Put a book in at `index`, keeping the open one open. Where it landed.
    pub fn insert(&mut self, index: usize, book: Value) -> usize {
        let index = index.min(self.books().len());
        let active = self.active();
        let had = !self.books().is_empty();
        self.books_mut().insert(index, book);
        if had && active >= index {
            self.set_active(active + 1);
        }
        index
    }

    pub fn remove(&mut self, index: usize) {
        self.books_mut().remove(index);
        let active = self.active();
        let last = self.books().len().saturating_sub(1);
        self.set_active(if active >= index { active.saturating_sub(1).min(last) } else { active });
    }
}

/// Every chart on a chart template brought to the studies it holds now, and
/// one whose template has gone left with what it showed, as its own.
pub fn follow_chart_templates(books: &mut [Value], templates: &[crate::templates::Template]) {
    for (_, pane) in crate::links::charts_mut(books) {
        let Some(id) = pane["template"].as_u64() else { continue };
        match templates.iter().find(|template| u64::from(template.id) == id) {
            // Compared as studies rather than as JSON: one written by an
            // older build reads the same with fewer fields, and is no change.
            Some(template) => {
                let has: Option<Vec<omacharts_engine::Indicator>> = serde_json::from_value(pane["indicators"].clone()).ok();
                if has.as_ref() != Some(&template.indicators) {
                    pane["indicators"] = serde_json::to_value(&template.indicators).unwrap_or(json!([]));
                }
            }
            None => pane["template"] = Value::Null,
        }
    }
}

/// A chart, as the CLI reports it.
pub fn panes(book: &Value) -> &[Value] {
    book["panes"].as_array().map(|p| p.as_slice()).unwrap_or(&[])
}

/// Which chart a command acts on: the one named, or the focused one.
///
/// `pos:N` counts along the arrangement in layout order and is the form worth
/// using. Rebuilding a chartbook hands out fresh pane ids, so an id read
/// before one names a different chart afterwards; a position names the same
/// place on the screen either way.
pub fn resolve_pane(book: &Value, wanted: Option<&str>) -> Result<u32, Fault> {
    let order = leaves(&book["layout"]);
    let ids: Vec<u32> = panes(book).iter().filter_map(|p| p["id"].as_u64()).map(|i| i as u32).collect();
    let Some(text) = wanted else {
        return book["focused"]
            .as_u64()
            .map(|id| id as u32)
            .filter(|id| ids.contains(id))
            .or_else(|| order.first().copied())
            .ok_or_else(|| Fault::new(EXIT_NOT_FOUND, "this chartbook has no charts".to_string()));
    };
    if let Some(rest) = text.strip_prefix("pos:") {
        let at: usize = rest
            .parse()
            .map_err(|_| Fault::usage(format!("{text:?} is not a position")))?;
        return order.get(at).copied().ok_or_else(|| {
            Fault::new(
                EXIT_NOT_FOUND,
                format!(
                    "this chartbook has {} charts, so there is no pos:{at}",
                    order.len()
                ),
            )
        });
    }
    let id: u32 = text
        .parse()
        .map_err(|_| Fault::usage(format!("{text:?} is not a chart; use pos:N or an id")))?;
    match ids.contains(&id) {
        true => Ok(id),
        false => Err(Fault::new(
            EXIT_NOT_FOUND,
            format!("this chartbook has no chart {id}; try `omacharts chart list`"),
        )),
    }
}

/// Where a chart sits in the arrangement, which is how it is named back.
pub fn position_of(book: &Value, id: u32) -> Option<usize> {
    leaves(&book["layout"]).iter().position(|leaf| *leaf == id)
}

/// The charts of a book, to change.
///
/// A failure rather than an `expect`: the arrangement is read back out of a
/// settings row that `config set workspace` can write anything into, and a
/// panic in a command aborts the window it is running inside.
pub fn panes_mut(book: &mut Value) -> Result<&mut Vec<Value>, Fault> {
    book["panes"].as_array_mut().ok_or_else(|| {
        Fault::new(EXIT_ERROR, "this chartbook has no list of charts in it".to_string())
    })
}

pub fn pane_mut(book: &mut Value, id: u32) -> Option<&mut Value> {
    book["panes"]
        .as_array_mut()?
        .iter_mut()
        .find(|p| p["id"].as_u64() == Some(id as u64))
}

/// A fresh chart, carrying the defaults the window would give it.
pub fn new_pane(
    id: u32,
    symbol: &str,
    suffix: Option<&str>,
    defaults: &crate::chart_defaults::ChartDefaults,
) -> Value {
    json!({
        "id": id,
        "symbol": symbol,
        "suffix": suffix,
        "timeframe": "1D",
        "indicators": [],
            "bar_style": defaults.bar_style.key(),
            "colouring": defaults.colouring.key(),
            "session": defaults.session.key(),
            "continuous": defaults.continuous.key(),
            "show_grid": defaults.show_grid,
            // On no group; whoever makes it puts it on the one it belongs on.
            "link": 0,
            "shows_drawings": defaults.shows_drawings.any(),
            "show_drawings": defaults.shows_drawings.key(),
            "sends_drawings": defaults.sends_drawings,
            "shows_legend": defaults.shows_legend,
        // What the chart is called among the drawings it makes, so it can
        // take them back if it stops sending.
        "drawing_uid": gtk::glib::uuid_string_random().to_string(),
        "drawings": [],
        "auto_scale": true,
        "log_scale": defaults.log_scale,
        "indicators_shown": true,
        "drawings_shown": true,
    })
}

/// A chart copied from another, which is what splitting one means.
pub fn copy_pane(from: &Value, id: u32) -> Value {
    let mut copy = from.clone();
    copy["id"] = json!(id);
    // Its own name among the drawings, not the one it was copied from.
    // Two charts answering to the same name means a switch on either takes
    // back what both of them drew — which is how splitting a chart and
    // turning sending off on the half made the other half's work vanish
    // as well.
    copy["drawing_uid"] = json!(gtk::glib::uuid_string_random().to_string());
    // A title is one chart's: the half a split makes starts without one, as
    // it does in the window.
    if let Some(fields) = copy.as_object_mut() {
        fields.remove("title");
    }
    copy
}

// -- the layout tree ------------------------------------------------------
//
// Serialised by the window as `{"leaf": 3}` or `{"split": {..}}`. Walked here
// rather than deserialised into the window's own enum, for the same reason as
// everything else in this file: a field this does not know about is a field
// it must not drop.

pub fn leaves(node: &Value) -> Vec<u32> {
    let mut out = Vec::new();
    collect(node, &mut out);
    out
}

fn collect(node: &Value, out: &mut Vec<u32>) {
    if let Some(id) = node.get("leaf").and_then(Value::as_u64) {
        out.push(id as u32);
    } else if let Some(split) = node.get("split") {
        collect(&split["first"], out);
        collect(&split["second"], out);
    }
}

/// Replace one leaf with a split holding it and a new chart.
pub fn split_leaf(node: &Value, id: u32, added: u32, horizontal: bool) -> Value {
    if node.get("leaf").and_then(Value::as_u64) == Some(id as u64) {
        return json!({"split": {
            "horizontal": horizontal,
            "ratio": 0.5,
            "first": {"leaf": id},
            "second": {"leaf": added},
        }});
    }
    match node.get("split") {
        None => node.clone(),
        Some(split) => {
            let mut inner = split.as_object().cloned().unwrap_or_default();
            inner.insert("first".into(), split_leaf(&split["first"], id, added, horizontal));
            inner.insert("second".into(), split_leaf(&split["second"], id, added, horizontal));
            Value::Object(Map::from_iter([("split".to_string(), Value::Object(inner))]))
        }
    }
}

/// The same tree with every leaf renamed at once, the way
/// [`crate::ui::pane::Node::relabel`] does it.
pub fn relabel(node: &Value, ids: &std::collections::HashMap<u32, u32>) -> Value {
    if let Some(id) = node.get("leaf").and_then(Value::as_u64) {
        let id = id as u32;
        return json!({"leaf": ids.get(&id).copied().unwrap_or(id)});
    }
    match node.get("split") {
        None => node.clone(),
        Some(split) => {
            let mut inner = split.as_object().cloned().unwrap_or_default();
            inner.insert("first".into(), relabel(&split["first"], ids));
            inner.insert("second".into(), relabel(&split["second"], ids));
            Value::Object(Map::from_iter([("split".to_string(), Value::Object(inner))]))
        }
    }
}

/// Drop a leaf, collapsing the split above it into its sibling.
///
/// `None` when the tree was only that leaf: a chartbook with no charts in it
/// is not an arrangement, so the caller refuses rather than writing one down.
pub fn remove_leaf(node: &Value, id: u32) -> Option<Value> {
    if node.get("leaf").and_then(Value::as_u64) == Some(id as u64) {
        return None;
    }
    let Some(split) = node.get("split") else { return Some(node.clone()) };
    match (remove_leaf(&split["first"], id), remove_leaf(&split["second"], id)) {
        (None, None) => None,
        (None, Some(kept)) | (Some(kept), None) => Some(kept),
        (Some(first), Some(second)) => {
            let mut inner = split.as_object().cloned().unwrap_or_default();
            inner.insert("first".into(), first);
            inner.insert("second".into(), second);
            Some(Value::Object(Map::from_iter([("split".to_string(), Value::Object(inner))])))
        }
    }
}

/// Which other charts' drawings a stored chart shows: its choice, or in a
/// chart written while it was a switch, what the switch did.
pub fn shows_drawings(pane: &serde_json::Value) -> omacharts_engine::drawings::ShowDrawings {
    use omacharts_engine::drawings::ShowDrawings;
    pane["show_drawings"]
        .as_str()
        .and_then(ShowDrawings::from_key)
        .unwrap_or_else(|| ShowDrawings::from_switch(pane["shows_drawings"].as_bool().unwrap_or(true)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(panes: Vec<u32>, layout: Value) -> Value {
        json!({
            "name": "",
            "layout": layout,
            "focused": panes.first().copied().unwrap_or(1),
            "panes": panes.iter().map(|id| new_pane(*id, "SPY", None, &Default::default())).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn splitting_a_leaf_leaves_both_charts_in_the_tree() {
        let tree = json!({"leaf": 1});
        let split = split_leaf(&tree, 1, 2, true);
        assert_eq!(leaves(&split), vec![1, 2]);
        assert_eq!(split["split"]["horizontal"], json!(true));
    }

    #[test]
    fn splitting_a_leaf_inside_a_split_leaves_the_rest_alone() {
        let tree = split_leaf(&json!({"leaf": 1}), 1, 2, true);
        let deeper = split_leaf(&tree, 2, 3, false);
        assert_eq!(leaves(&deeper), vec![1, 2, 3]);
    }

    #[test]
    fn closing_a_chart_hands_its_space_to_its_sibling() {
        let tree = split_leaf(&json!({"leaf": 1}), 1, 2, true);
        assert_eq!(leaves(&remove_leaf(&tree, 2).unwrap()), vec![1]);
    }

    #[test]
    fn closing_the_only_chart_leaves_nothing_to_write_down() {
        assert!(remove_leaf(&json!({"leaf": 1}), 1).is_none());
    }

    /// A split's ratio is where somebody dragged the divider. Closing a chart
    /// elsewhere in the tree must not quietly centre it again.
    #[test]
    fn a_divider_somebody_moved_stays_where_they_put_it() {
        let mut tree = split_leaf(&json!({"leaf": 1}), 1, 2, true);
        tree["split"]["ratio"] = json!(0.3);
        let deeper = split_leaf(&tree, 2, 3, false);
        let pruned = remove_leaf(&deeper, 3).unwrap();
        assert_eq!(pruned["split"]["ratio"], json!(0.3));
    }

    /// Two books naming the same pane is what collapsed a layout before, so
    /// ids are handed out from across every book rather than from one.
    #[test]
    fn a_new_chart_never_takes_an_id_another_chartbook_is_using() {
        let workspace = Workspace::of(
            json!({
                "books": [book(vec![1, 2], json!({"leaf": 1})), book(vec![7], json!({"leaf": 7}))],
                "active": 0,
            }),
            1,
        );
        assert_eq!(workspace.next_pane(), 8);
    }

    /// Ids are handed out afresh every time an arrangement is rebuilt, so the
    /// only thing that still names the same chart afterwards is where it sits.
    #[test]
    fn a_chart_is_named_by_where_it_sits_as_well_as_by_its_id() {
        let tree = split_leaf(&json!({"leaf": 4}), 4, 9, true);
        let book = json!({
            "layout": tree,
            "focused": 9,
            "panes": [new_pane(4, "SPY", None, &Default::default()), new_pane(9, "QQQ", None, &Default::default())],
        });
        assert_eq!(resolve_pane(&book, Some("pos:0")).unwrap(), 4);
        assert_eq!(resolve_pane(&book, Some("pos:1")).unwrap(), 9);
        assert_eq!(resolve_pane(&book, Some("9")).unwrap(), 9);
        assert_eq!(resolve_pane(&book, None).unwrap(), 9, "no target means the focused one");
        assert_eq!(position_of(&book, 9), Some(1));
        assert_eq!(resolve_pane(&book, Some("pos:7")).unwrap_err().code, EXIT_NOT_FOUND);
    }

    #[test]
    fn a_chartbook_nobody_renamed_answers_to_its_position() {
        let workspace = Workspace::of(json!({"books": [book(vec![1], json!({"leaf": 1}))], "active": 0}), 1);
        assert_eq!(workspace.name_of(0), "Chartbook 1");
        assert_eq!(workspace.find("chartbook 1").unwrap(), 0);
    }

    #[test]
    fn two_chartbooks_with_one_name_have_to_be_told_apart_by_id() {
        let mut named = book(vec![1], json!({"leaf": 1}));
        named["name"] = json!("Macro");
        let workspace = Workspace::of(json!({"books": [named.clone(), named], "active": 0}), 1);
        let fault = workspace.find("Macro").unwrap_err();
        assert!(fault.message.contains("id:0"), "{}", fault.message);
    }

    /// The window gains fields over time, and the CLI is not rebuilt in step
    /// with somebody's database. Editing a book must carry through whatever
    /// it did not recognise.
    #[test]
    fn editing_a_chartbook_keeps_fields_this_version_knows_nothing_about() {
        let store = Store::memory().unwrap();
        store.set_setting(
            crate::windows::LEGACY,
            &json!({
                "books": [{
                    "name": "Macro",
                    "layout": {"leaf": 1},
                    "focused": 1,
                    "panes": [{"id": 1, "symbol": "SPY", "something_new": 42}],
                    "a_field_from_the_future": true,
                }],
                "active": 0,
            })
            .to_string(),
        );

        let mut workspace = Workspace::load(&store);
        workspace.book_mut(0).unwrap()["name"] = json!("Rates");
        workspace.save(&store);

        let back = Workspace::load(&store);
        assert_eq!(back.book(0).unwrap()["a_field_from_the_future"], json!(true));
        assert_eq!(back.book(0).unwrap()["panes"][0]["something_new"], json!(42));
        assert_eq!(back.name_of(0), "Rates");
    }
}

