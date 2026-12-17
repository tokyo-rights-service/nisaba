//! One ordered set of views per native window. IDs in the journal are
//! local to that snapshot. No tab index or file path is used as identity.
use super::*;

// The header backs up window-level metadata independently of the active
// document. Keep per-tab records readable by earlier builds.
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Layout {
    pub(crate) workspace: Option<Value>,
    pub(crate) front: Option<usize>,
    #[serde(default)]
    windows: Vec<WindowState>,
}

#[derive(Serialize, Deserialize)]
struct WindowState {
    workspace: Option<Value>,
    placement: Option<Value>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Member {
    id: usize,
    order: usize,
    pinned: bool,
    active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace: Option<Value>,
    #[serde(
        default,
        deserialize_with = "restore_split",
        skip_serializing_if = "Option::is_none"
    )]
    split: Option<Split>,
}

// An obsolete or malformed secondary pane must not drop the enclosing
// window, its tabs, or the folder tree from a recovery snapshot.
fn restore_split<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Split>, D::Error> {
    let raw = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value::<Split>(raw).ok().map(|mut side| {
        side.percent = side.percent.clamp(25, 75);
        side
    }))
}

impl Member {
    pub(super) fn reset_split(&mut self) {
        self.split = None;
    }
}

// A split belongs to an item, not to its current index in the strip.
pub(super) struct LocalSplit {
    pub origin: Entity<Input>,
    pub input: Entity<Input>,
    pub below: bool,
    pub percent: u8,
    pub focused: bool,
}

pub(super) struct Item {
    pub input: Entity<Input>,
    pub pinned: bool,
}

pub(super) struct Group {
    pub id: u64,
    pub items: Vec<Item>,
    pub active: usize,
    pub handle: Option<AnyWindowHandle>,
    pub placement: Option<Value>,
    pub bounds: Option<gpui::Bounds<gpui::Pixels>>,
    pub sidebar: Entity<detached::Sidebar>,
    pub closed: Vec<PathBuf>,
    pub pending_macro: bool,
    pub split: Option<LocalSplit>,
}

impl Group {
    pub fn input(&self) -> &Entity<Input> {
        &self.items[self.active].input
    }
    pub fn current(&self, w: &Window, cx: &App) -> &Entity<Input> {
        self.split
            .as_ref()
            .filter(|side| side.input.read(cx).focused(w))
            .map_or_else(|| self.input(), |side| &side.input)
    }
    pub fn composing(&self, cx: &App) -> bool {
        self.input().read(cx).composing()
            || self
                .split
                .as_ref()
                .is_some_and(|side| side.input.read(cx).composing())
    }
    pub fn width_ratio(&self) -> f32 {
        self.split
            .as_ref()
            .filter(|side| !side.below)
            .map_or(1., |side| f32::from(side.percent) / 100.)
    }
    pub fn move_to(&mut self, from: usize, to: usize) {
        if from >= self.items.len()
            || to >= self.items.len()
            || self.items[from].pinned != self.items[to].pinned
        {
            return;
        }
        let input = self.input().clone();
        let item = self.items.remove(from);
        self.items.insert(to, item);
        self.active = self.items.iter().position(|t| t.input == input).unwrap();
    }
    pub fn pin(&mut self) {
        let mut tab = self.items.remove(self.active);
        tab.pinned = !tab.pinned;
        self.active = self.items.partition_point(|t| t.pinned);
        self.items.insert(self.active, tab);
    }
}
impl Hub {
    pub(super) fn group(&self, id: u64) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }
    pub(super) fn group_mut(&mut self, id: u64) -> Option<&mut Group> {
        self.groups.iter_mut().find(|g| g.id == id)
    }
    pub(super) fn peer(&self, input: &Entity<Input>) -> Option<&Peer> {
        self.peers.iter().find(|v| &v.input == input)
    }
    pub(super) fn remove_split(&mut self, id: u64) {
        if let Some(side) = self.group_mut(id).and_then(|g| g.split.take()) {
            self.peers.retain(|p| p.input != side.input);
        }
    }
}
impl Editor {
    pub fn update_window_paths(
        &mut self,
        op: file_ops::Operation,
        old: &Path,
        dest: Option<&Path>,
        origin: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        for group in &mut self.views.groups {
            operations::update_history(&mut group.closed, op, old, dest);
            group.sidebar.update(cx, |s, cx| {
                s.update_paths(op, old, dest, origin == Some(group.id), cx)
            });
        }
    }
    pub fn window_labels(&self, index: usize) -> String {
        let tab = &self.tabs[index];
        let mut labels = vec![];
        if !tab.views.hidden {
            labels.push(tr!("主画面", "Main window", "主窗口", "기본 창").to_string());
        }
        for (n, g) in self.views.groups.iter().enumerate() {
            if g.items.iter().any(|item| {
                self.views
                    .peer(&item.input)
                    .is_some_and(|p| tab.file.document().same_document(p.revision))
            }) {
                labels.push(trf!(
                    "別窓 {}",
                    "Separate window {}",
                    "独立窗口 {}",
                    "별도 창 {}",
                    n + 1
                ));
            }
        }
        labels.join("・")
    }

    pub fn has_window(&self, index: usize) -> bool {
        self.views
            .peers
            .iter()
            .any(|p| p.detached && self.tabs[index].file.document().same_document(p.revision))
    }

    pub fn hide_main_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.tabs[index].views.split.is_some() {
            self.remove_side();
        }
        self.tabs[index].views.hidden = true;
        self.tabs[index].pinned = false;
        if self.active == index {
            self.active = self.next_tab(true);
            if self.active == index {
                self.active = self.tabs.len();
                self.tabs
                    .push(Tab::configured(&self.input.read(cx).settings().options));
            }
            self.sync(cx);
        } else {
            self.refresh_find(cx);
        }
        self.schedule(cx);
    }

    pub fn snapshot_windows(&mut self, cx: &App) -> Layout {
        let mut layout = Layout {
            front: self
                .views
                .groups
                .iter()
                .position(|g| Some(g.id) == self.views.front),
            ..Default::default()
        };
        for t in &mut self.tabs {
            t.views.window = None;
            t.views.others.clear();
        }
        for (id, g) in self.views.groups.iter().enumerate() {
            let workspace = serde_json::to_value(g.sidebar.read(cx).workspace.saved()).ok();
            layout.windows.push(WindowState {
                workspace: workspace.clone(),
                placement: g.placement.clone(),
            });
            for (order, item) in g.items.iter().enumerate() {
                let Some(p) = self.views.peer(&item.input) else {
                    continue;
                };
                let Some(idx) = tab_index(&self.tabs, p.revision) else {
                    continue;
                };
                let active = order == g.active;
                let member = Member {
                    id,
                    order,
                    pinned: item.pinned,
                    active,
                    split: g
                        .split
                        .as_ref()
                        .filter(|side| side.origin == item.input)
                        .and_then(|side| {
                            let peer = self.views.peer(&side.input)?;
                            Some(Split {
                                below: side.below,
                                percent: side.percent,
                                focused: side.focused,
                                page: peer.page.clone(),
                                cursor: peer.absolute(side.input.read(cx)).into(),
                            })
                        }),
                    workspace: if active { workspace.clone() } else { None },
                };
                let slot = Detached {
                    member: Some(member),
                    format: p.format.clone(),
                    page: p.page.clone(),
                    cursor: p.absolute(item.input.read(cx)).into(),
                    placement: if active { g.placement.clone() } else { None },
                };
                let saved = &mut self.tabs[idx].views;
                if saved.window.is_none() {
                    saved.window = Some(slot)
                } else {
                    saved.others.push(slot)
                }
            }
        }
        layout
    }

    pub(super) fn restore_groups(
        &mut self,
        restore_focus: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let layout = std::mem::take(&mut self.views.layout);
        let mut groups = std::collections::BTreeMap::new();
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let slots = tab
                .views
                .window
                .take()
                .into_iter()
                .chain(tab.views.others.drain(..));
            for slot in slots {
                // Older records describe one window per document.
                let id = slot.member.as_ref().map_or((false, i), |m| (true, m.id));
                let entries = groups.entry(id).or_insert_with(Vec::new);
                if !entries.iter().any(|(index, _)| *index == i) {
                    entries.push((i, slot));
                }
            }
        }
        for ((grouped, id), mut entries) in groups {
            entries.sort_by_key(|(_, s)| s.member.as_ref().map(|m| (!m.pinned, m.order)));
            if grouped {
                let active = entries
                    .iter()
                    .position(|(_, slot)| slot.member.as_ref().is_some_and(|m| m.active))
                    .unwrap_or(0);
                let slot = &mut entries[active].1;
                if let Some(state) = layout.windows.get(id) {
                    if !slot
                        .placement
                        .as_ref()
                        .is_some_and(placement::valid_placement)
                    {
                        slot.placement.clone_from(&state.placement);
                    }
                    if let Some(m) = &mut slot.member
                        && !m
                            .workspace
                            .as_ref()
                            .is_some_and(|v| workspace::Saved::deserialize(v).is_ok())
                    {
                        m.workspace.clone_from(&state.workspace);
                    }
                }
                if restore_focus && layout.front == Some(id) {
                    self.views.front = Some(self.views.serial + 1);
                }
            }
            self.create_group(entries, true, None, w, cx);
        }
        for i in 0..self.tabs.len() {
            if !self.has_window(i) {
                self.tabs[i].views.hidden = false;
            }
        }
    }

    pub(super) fn open_detached(
        &mut self,
        index: usize,
        source: Option<&Entity<Input>>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let t = &self.tabs[index];
        let origin = source.and_then(|widget| self.views.peer(widget));
        let inherited = source
            .and_then(|input| {
                self.views.groups.iter().find(|g| {
                    g.input() == input || g.split.as_ref().is_some_and(|side| &side.input == input)
                })
            })
            .map(|g| g.sidebar.read(cx).workspace.saved());
        let slot = Detached {
            format: origin.and_then(|p| p.format.clone()),
            cursor: origin
                .map_or(t.selection, |p| p.absolute(p.input.read(cx)))
                .into(),
            page: origin.map_or(&t.page, |p| &p.page).clone(),
            ..Default::default()
        };
        self.create_group(vec![(index, slot)], false, inherited, w, cx)
    }

    fn create_group(
        &mut self,
        entries: Vec<(usize, Detached)>,
        restore: bool,
        inherited: Option<workspace::Saved>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let mut items = vec![];
        let mut split = None;
        let mut placement = None;
        let mut workspace = inherited.unwrap_or_else(|| self.workspace.saved());
        let mut active = 0;
        let mut title = String::new();
        for (i, slot) in entries {
            let m = slot.member.unwrap_or_default();
            if m.active || items.is_empty() {
                active = items.len();
                placement = slot.placement;
                title = self.tabs[i].title();
                if let Some(saved) = m.workspace.and_then(|v| serde_json::from_value(v).ok()) {
                    workspace = saved;
                }
            }
            let input = self.add_view(i, true, slot.page, slot.cursor.state(&self.tabs[i]), cx);
            if let Some(format) = slot.format {
                self.views
                    .peers
                    .iter_mut()
                    .find(|p| p.input == input)
                    .unwrap()
                    .format = Some(format);
            }
            if split.is_none()
                && let Some(side) = m.split
            {
                let state = side.cursor.state(&self.tabs[i]);
                split = Some(LocalSplit {
                    origin: input.clone(),
                    input: self.add_view(i, true, side.page, state, cx),
                    below: side.below,
                    percent: side.percent,
                    focused: side.focused,
                });
            }
            items.push(Item {
                input,
                pinned: m.pinned,
            });
        }
        if !self.input.read(cx).settings().options.window || self.preferences.reset_position {
            placement = None;
        }
        self.views.serial += 1;
        let id = self.views.serial;
        self.views.groups.push(Group {
            id,
            split,
            items,
            active,
            placement,
            bounds: None,
            sidebar: cx.new(|cx| detached::Sidebar::new(workspace, cx)),
            closed: vec![],
            pending_macro: false,
            handle: None,
        });
        self.launch_group(id, title, restore, w, cx);
    }

    pub(crate) fn local_tab(
        &mut self,
        id: u64,
        path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.ready_to_close(cx)?;
        ensure!(
            !self.macros.recording && self.confirm.is_none(),
            tr!(
                "主画面の操作を完了してください",
                "Finish the action in the main window",
                "请完成主窗口中的操作",
                "기본 창에서 작업을 완료하세요"
            )
        );
        ensure!(
            self.views.group(id).is_some(),
            tr!(
                "窓が閉じられました",
                "Window closed",
                "窗口已关闭",
                "창이 닫혔습니다"
            )
        );
        let index = if let Some(path) = path {
            self.load_document(path, None, true, cx)?
        } else {
            let mut t = Tab::configured(&self.input.read(cx).settings().options);
            t.views.hidden = true;
            self.tabs.push(t);
            self.tabs.len() - 1
        };
        self.attach_local(id, index, cx);
        Ok(())
    }

    pub(super) fn attach_local(
        &mut self,
        id: u64,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Entity<Input> {
        let t = &self.tabs[index];
        let target = t.file.path().map(PathBuf::from);
        let existing = self.views.group(id).unwrap().items.iter().position(|item| {
            self.views
                .peer(&item.input)
                .is_some_and(|p| t.file.document().same_document(p.revision))
        });
        let active = if let Some(at) = existing {
            at
        } else {
            let input = self.add_view(index, true, t.page.clone(), t.selection, cx);
            let group = self.views.group_mut(id).unwrap();
            group.items.push(Item {
                input,
                pinned: false,
            });
            group.items.len() - 1
        };
        let g = self.views.group_mut(id).unwrap();
        g.active = active;
        if let Some(path) = target {
            g.closed.retain(|p| *p != path);
        }
        let input = g.input().clone();
        self.schedule(cx);
        cx.notify();
        input
    }

    // Closing a view must never discard the last copy of an unsaved note.
    // A dirty document without any remaining window returns to the main strip.
    pub(super) fn close_local(
        &mut self,
        id: u64,
        tab: Option<usize>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(at) = self.views.groups.iter().position(|g| g.id == id) else {
            return true;
        };
        if self.views.editing == Some(id) {
            return false;
        }
        let g = &self.views.groups[at];
        // None closes the window. A tab label can also name a background tab.
        let target = tab.unwrap_or(g.active);
        let done = tab.is_none() || g.items.len() == 1;
        if done
            || g.split
                .as_ref()
                .is_some_and(|side| side.origin == g.items[target].input)
        {
            self.views.remove_split(id);
        }
        if done && self.views.front == Some(id) {
            self.views.front = None;
        }
        let removed = if done {
            self.views.groups.remove(at).items
        } else {
            let g = &mut self.views.groups[at];
            let item = g.items.remove(target);
            g.active = (g.active - usize::from(target < g.active)).min(g.items.len() - 1);
            vec![item]
        };
        for item in removed {
            let Some(pos) = self.views.peers.iter().position(|v| v.input == item.input) else {
                continue;
            };
            let peer = self.views.peers.remove(pos);
            let Some(i) = tab_index(&self.tabs, peer.revision) else {
                continue;
            };
            if !done && let Some(path) = self.tabs[i].file.path() {
                let closed = &mut self.views.groups[at].closed;
                closed.push(path.to_owned());
                if closed.len() > 20 {
                    closed.remove(0);
                }
            }
            if self.tabs[i].views.hidden && !self.has_window(i) {
                if self.tabs[i].file.document().dirty()
                    || self.tabs[i].loading.saving
                    || self.active == i
                    || self.macros.playing()
                {
                    if peer.current(self.tabs[i].file.document()) {
                        self.tabs[i].selection = peer.absolute(item.input.read(cx));
                        if self.tabs[i].file.is_streamed() {
                            self.tabs[i].page = peer.page;
                        }
                    }
                    self.tabs[i].views.hidden = false;
                    self.notice = trf!(
                        "{} を主画面に残しました",
                        "Kept {} in the main window",
                        "已将 {} 保留在主窗口",
                        "기본 창에 {} 유지",
                        self.tabs[i].title()
                    );
                } else {
                    self.tabs.remove(i);
                    if i < self.active {
                        self.active -= 1;
                    }
                }
            }
        }
        self.refresh_find(cx);
        self.schedule(cx);
        cx.notify();
        done
    }
}

#[cfg(test)]
mod tests {
    use super::Saved;
    use serde_json::json;

    #[test]
    fn restore_secondary_view_only_with_valid_state_and_unchanged_file() {
        let cursor = json!({"anchor":130000,"head":130015,"scroll":[4.,12.]});
        let side = json!({"cursor":cursor,"below":true,"percent":255,"focused":true,
            "page":{"start":100000,"end":150000}});
        let mut record = json!({"window":{"cursor":cursor,"member":{"id":5,"pinned":false,
            "order":2,"active":false,"split":side}}});
        let restore = |record, changed| {
            Saved::decode(Some(record), changed).encode().unwrap()["window"]["member"].clone()
        };
        let member = restore(record.clone(), false);
        assert_eq!(member["split"]["percent"], 75);
        assert_eq!(member["split"]["cursor"], cursor);
        assert_eq!(member["split"]["page"]["start"], 100000);
        assert_eq!(member["split"]["focused"], true);
        assert!(restore(record.clone(), true)["split"].is_null());

        record["window"]["member"]["split"] = json!({"obsolete":true});
        let member = restore(record, false);
        assert_eq!(member["id"], 5);
        assert_eq!(member["order"], 2);
        assert!(member["split"].is_null());
    }
}
