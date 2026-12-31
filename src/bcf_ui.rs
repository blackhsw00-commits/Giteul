//! BCF 이슈 창: 만들기, 고치기, 뷰포인트, 가져오기와 내보내기.

use crate::attach;
use crate::bcf::{self, Comment, Document, PRIORITIES, STATUSES, TYPES, Topic, TopicView};
use crate::i18n::{tr, trf};
use crate::model::{Category, Prism};
use crate::view::Paint;
use crate::{App, ViewId};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use eframe::egui::{self, Rect};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    /// 고른 이슈와 뷰포인트의 GUID
    topic: Option<String>,
    view: Option<String>,
    filter: String,
    comment: String,
    author: String,
    /// 스크린샷을 찍는 중: (이슈, 뷰포인트, 지난 프레임 수)
    capture: Option<(String, String, u32)>,
    arrived: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
    /// 마지막으로 그린 3D 화면의 영역
    pub view_rect: Option<Rect>,
    /// 이슈 뷰포인트에 레드라인을 그리는 중
    pub redline: bool,
    textures: HashMap<String, egui::TextureHandle>,
}

impl Panel {
    /// 스크린샷에 창이 찍히지 않도록 잠시 숨긴다.
    pub fn capturing(&self) -> bool {
        self.capture.is_some()
    }

    /// 화면에 보여 줄 레드라인의 (이슈, 뷰포인트)
    pub fn shown(&self) -> Option<(&str, &str)> {
        Some((self.topic.as_deref()?, self.view.as_deref()?)).filter(|_| self.open)
    }

    fn author(&self) -> String {
        if !self.author.trim().is_empty() {
            return self.author.trim().to_string();
        }
        ["USERNAME", "USER"].iter().find_map(|k| std::env::var(k).ok()).unwrap_or_else(|| "Giteul".into())
    }
}

/// 가로 1024 이하로 줄인다 (파일이 커지지 않게).
fn shrink(image: &egui::ColorImage, area: [usize; 4]) -> (u32, u32, Vec<u8>) {
    let [x0, y0, x1, y1] = area;
    let step = (x1 - x0).div_ceil(1024).max(1);
    let (w, h) = ((x1 - x0) / step, (y1 - y0) / step);
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let c = image.pixels()[(y0 + y * step) * image.width() + x0 + x * step];
            out.extend([c.r(), c.g(), c.b(), 255]);
        }
    }
    (w as u32, h as u32, out)
}

impl App {
    /// 지금 3D 화면의 뷰포인트. 레드라인은 보고 있는 저장 뷰포인트의 것을 가져온다.
    fn capture_view(&self, selection: &[u64]) -> TopicView {
        let settings = self.project.view_settings.get("3d").copied().unwrap_or_default();
        let hidden: Vec<u64> = self.hidden.iter().copied().collect();
        let mut view = TopicView::capture(&self.project, &self.cam3, settings, selection, &hidden, self.shown_redlines());
        // 공유 구성요소를 고른 상태면 그 구성요소의 GUID를 기록한다.
        if let Some(id) = self.part.as_ref().map(|p| p.0).filter(|id| selection == [*id]) {
            let parts = self.project.parts(id);
            let shared = |path: &str| parts.iter().any(|p| p.path == path && p.nested.shared);
            // 고른 것이 모두 공유 구성요소일 때만 각각의 GUID를 쓴다. 섞여 있으면 상위 객체를 기록한다.
            if self.part_paths().iter().all(|p| shared(p.1)) {
                view.selection = self.part_paths().iter().map(|p| crate::ifc::part_element_guid(p.0, p.1)).collect();
            }
        }
        view
    }

    /// 보고 있는 뷰포인트의 객체 색
    pub(crate) fn issue_paint(&self) -> Option<Paint> {
        let (topic, view) = self.issues.shown()?;
        let view = self.project.issues.iter().find(|t| t.guid == topic)?.views.iter().find(|v| v.guid == view)?;
        let colors = view.colors(&self.project);
        (!colors.is_empty()).then_some(Paint { colors, dim: false })
    }

    /// 이슈의 첨부 문서, 관련 이슈, BIM Snippet
    fn issue_extras(&mut self, ui: &mut egui::Ui, list: &mut [Topic], i: usize) {
        let titles: Vec<(String, String)> = list.iter().map(|t| (t.guid.clone(), t.title.clone())).collect();
        let t = &mut list[i];
        ui.separator();
        ui.label(tr("Documents", "첨부 문서"));
        let mut remove = None;
        for (n, d) in t.documents.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                if d.url.is_empty() {
                    ui.label(&d.name);
                    if ui.button(tr("Save As…", "저장…")).clicked() {
                        self.save_attachment(&d.name, &d.data);
                    }
                } else {
                    // 주소는 열지 않고 보여 주기만 한다.
                    ui.add(egui::Label::new(&d.url).wrap());
                }
                if ui.button("×").clicked() {
                    remove = Some(n);
                }
            });
        }
        if let Some(n) = remove {
            t.documents.remove(n);
        }
        if ui.button(tr("Attach File…", "파일 첨부…")).clicked()
            && let Some(path) = rfd::FileDialog::new().add_filter(tr("Documents", "문서"), &attach::ALLOWED).pick_file()
        {
            let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            // 큰 파일은 읽기 전에 거절한다.
            let size = std::fs::metadata(&path).map_or(0, |m| m.len());
            let read = if size > attach::FILE_LIMIT as u64 {
                Err(trf!("{name}: larger than 10 MB", "{name}: 10 MB를 넘습니다"))
            } else {
                std::fs::read(&path).map_err(|e| e.to_string())
            };
            match read.and_then(|data| attach::check(&name, &data, t.attached()).map(|name| (name, data))) {
                Ok((name, data)) => {
                    t.documents.push(Document { guid: bcf::new_guid(), name, data: STANDARD.encode(data), ..Document::default() })
                }
                Err(e) => self.message = e,
            }
        }
        if let Some(x) = &t.snippet {
            let mut drop = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(trf!("BIM Snippet: {} {}", "BIM Snippet: {} {}", x.kind, if x.url.is_empty() { &x.name } else { &x.url }));
                if x.url.is_empty() && ui.button(tr("Save As…", "저장…")).clicked() {
                    self.save_attachment(&x.name, &x.data);
                }
                drop = ui.button("×").clicked();
            });
            if drop {
                t.snippet = None;
            }
        }
        ui.separator();
        ui.label(tr("Related issues", "관련 이슈"));
        let (mut jump, mut unlink) = (None, None);
        for g in &t.related {
            ui.horizontal(|ui| {
                match titles.iter().find(|x| x.0 == *g) {
                    Some((_, title)) => {
                        if ui.link(title).clicked() {
                            jump = Some(g.clone());
                        }
                    }
                    None => {
                        ui.weak(trf!("Not in this project: {g}", "이 프로젝트에 없음: {g}"));
                    }
                }
                if ui.button("×").clicked() {
                    unlink = Some(g.clone());
                }
            });
        }
        let mut link = None;
        egui::ComboBox::from_id_salt("related issues").selected_text(tr("Link issue…", "이슈 연결…")).show_ui(ui, |ui| {
            for (g, title) in titles.iter().filter(|x| x.0 != t.guid && !t.related.contains(&x.0)) {
                if ui.selectable_label(false, title).clicked() {
                    link = Some(g.clone());
                }
            }
        });
        // 연결은 양쪽에 남긴다.
        let own = t.guid.clone();
        if let Some(g) = link {
            list[i].related.push(g.clone());
            if let Some(other) = list.iter_mut().find(|t| t.guid == g).filter(|t| !t.related.contains(&own)) {
                other.related.push(own.clone());
            }
        }
        if let Some(g) = unlink {
            list[i].related.retain(|x| *x != g);
            if let Some(other) = list.iter_mut().find(|t| t.guid == g) {
                other.related.retain(|x| *x != own);
            }
        }
        if let Some(g) = jump {
            (self.issues.topic, self.issues.view) = (Some(g), None);
        }
    }

    fn save_attachment(&mut self, name: &str, data: &str) {
        let Some(path) = rfd::FileDialog::new().set_file_name(attach::safe_name(name)).save_file() else { return };
        let result = STANDARD.decode(data).map_err(|e| e.to_string()).and_then(|d| std::fs::write(&path, d).map_err(|e| e.to_string()));
        self.message = match result {
            Ok(()) => trf!("Saved: {}", "저장: {}", path.display()),
            Err(e) => trf!("Save failed: {e}", "저장 실패: {e}"),
        };
    }

    fn new_topic(&mut self, mut topic: Topic, selection: &[u64]) {
        // 3D가 아닌 화면에서 만들면 선택한 객체(없으면 전체)가 보이게 맞춘다.
        if self.view != ViewId::ThreeD {
            let mut prisms = self.project.prisms().to_vec();
            prisms.retain(|p| selection.is_empty() || selection.contains(&p.owner));
            for (u, o) in selection.iter().filter_map(|&id| self.project.link_object(id)) {
                prisms.extend(u.triangles(o).iter().map(|t| {
                    let (lo, hi) = (t[0].z.min(t[1].z).min(t[2].z), t[0].z.max(t[1].z).max(t[2].z));
                    Prism::new(0, Category::Component, t.iter().map(|p| p.truncate()).collect(), lo, hi)
                }));
            }
            self.cam3.fit(&prisms);
            self.need_fit = false;
        }
        let view = self.capture_view(selection);
        topic.guid = bcf::new_guid();
        topic.author = self.issues.author();
        topic.created = bcf::now();
        topic.status = STATUSES[0].into();
        self.issues.open = true;
        self.issues.topic = Some(topic.guid.clone());
        self.issues.view = Some(view.guid.clone());
        self.request_snapshot(&topic.guid, &view.guid);
        topic.views.push(view);
        self.edit(|p| p.issues.push(topic));
    }

    /// Clash 결과를 이슈로 만든다. 이미 있으면 그 이슈를 연다.
    pub(crate) fn issue_from_clash(&mut self, test: &str, name: &str, a: u64, b: u64) {
        let link = Some((test.to_string(), a, b));
        if let Some(t) = self.project.issues.iter().find(|t| t.clash == link) {
            (self.issues.open, self.issues.topic) = (true, Some(t.guid.clone()));
            self.issues.view = t.views.first().map(|v| v.guid.clone());
            return;
        }
        let description = format!("{}\n{}", crate::analysis::label(&self.project, a), crate::analysis::label(&self.project, b));
        let topic = Topic { title: format!("{test} - {name}"), description, kind: "Clash".into(), clash: link, ..Topic::default() };
        let exists = |id: &u64| self.project.element(*id).is_some() || self.project.link_object(*id).is_some();
        let selection: Vec<u64> = [a, b].into_iter().filter(exists).collect();
        self.selection = selection.clone();
        self.new_topic(topic, &selection);
        // 다른 프로그램에서도 A는 빨강, B는 초록으로 보이게 한다.
        let coloring = [("F23D33", a), ("2ECC5C", b)]
            .iter()
            .filter(|(_, id)| selection.contains(id))
            .map(|(color, id)| {
                let linked = self.project.link_object(*id).map(|(_, o)| o.guid.clone());
                (color.to_string(), vec![linked.unwrap_or_else(|| crate::ifc::element_guid(*id))])
            })
            .collect();
        let Some(guid) = self.issues.topic.clone() else { return };
        self.edit(|p| {
            if let Some(view) = p.issues.iter_mut().find(|t| t.guid == guid).and_then(|t| t.views.first_mut()) {
                view.coloring = coloring;
            }
        });
    }

    fn request_snapshot(&mut self, topic: &str, view: &str) {
        self.open_view(ViewId::ThreeD);
        self.issues.capture = Some((topic.to_string(), view.to_string(), 0));
    }

    /// 매 프레임: 창을 숨긴 화면이 그려진 뒤 스크린샷을 받아 뷰포인트에 넣는다.
    pub(crate) fn snapshot_step(&mut self, ctx: &egui::Context) {
        let Some((topic, view, frames)) = self.issues.capture.clone() else { return };
        ctx.request_repaint();
        let arrived = self.issues.arrived.clone();
        if frames == 2 {
            if let Ok(mut slot) = arrived.lock() {
                *slot = None;
            }
            let (slot, again) = (arrived.clone(), ctx.clone());
            ctx.request_screenshot(move |image| {
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(image);
                }
                again.request_repaint();
            });
        }
        let image = arrived.lock().ok().and_then(|mut s| s.take());
        match image.filter(|_| frames > 2) {
            None if frames < 120 => self.issues.capture = Some((topic, view, frames + 1)),
            None => {
                self.issues.capture = None;
                self.message = tr("Could not take a screenshot", "스크린샷을 찍지 못했습니다").into();
            }
            Some(image) => {
                self.issues.capture = None;
                let Some(rect) = self.issues.view_rect else { return };
                let scale = ctx.pixels_per_point();
                let at = |v: f32, max: usize| ((v * scale).round().max(0.0) as usize).min(max);
                let area = [
                    at(rect.left(), image.width()),
                    at(rect.top(), image.height()),
                    at(rect.right(), image.width()),
                    at(rect.bottom(), image.height()),
                ];
                if area[2] <= area[0] || area[3] <= area[1] {
                    return;
                }
                let (w, h, rgba) = shrink(&image, area);
                let Ok(png) = bcf::encode_png(w, h, &rgba) else { return };
                self.issues.textures.remove(&view);
                self.edit(|p| {
                    if let Some(v) = p.issues.iter_mut().filter(|t| t.guid == topic).flat_map(|t| &mut t.views).find(|v| v.guid == view) {
                        v.snapshot = png;
                    }
                });
            }
        }
    }

    /// 뷰포인트의 카메라, 숨김, 선택, 단면 상자를 화면에 적용한다.
    fn show_issue_view(&mut self, view: &TopicView) {
        self.open_view(ViewId::ThreeD);
        view.view.apply(&mut self.cam3);
        self.need_fit = false;
        self.hidden = view.hidden(&self.project).into_iter().collect();
        self.selection = view.selected(&self.project);
        let parts = view.selected_parts(&self.project);
        self.part = parts.as_ref().map(|(id, paths)| (*id, paths[0].clone()));
        self.part_more = parts.map_or_else(Vec::new, |(_, paths)| paths[1..].to_vec());
        let mut settings = self.project.view_settings.get("3d").copied().unwrap_or_default();
        if settings.section_box != view.view.settings.section_box {
            settings.section_box = view.view.settings.section_box;
            self.edit(|p| p.view_settings.insert("3d".to_string(), settings));
        }
        self.issues.view = Some(view.guid.clone());
    }

    pub(crate) fn issue_window(&mut self, ctx: &egui::Context) {
        if !self.issues.open {
            self.issues.redline = false;
            return;
        }
        let mut open = true;
        egui::Window::new(tr("Issues (BCF)", "이슈 (BCF)"))
            .open(&mut open)
            .default_pos([ctx.content_rect().right() - 430.0, 110.0])
            .default_width(400.0)
            .default_height(580.0)
            .vscroll(true)
            .show(ctx, |ui| self.issue_contents(ui));
        self.issues.open = open;
    }

    fn issue_contents(&mut self, ui: &mut egui::Ui) {
        let mut list = self.project.issues.clone();
        let mut create = false;
        let mut import = false;
        let mut export = None;
        let mut show = None;
        ui.horizontal(|ui| {
            create = ui.button(tr("New Issue", "새 이슈")).clicked();
            import = ui.button(tr("Import…", "가져오기…")).clicked();
            ui.add_enabled_ui(!list.is_empty(), |ui| {
                if ui.button(tr("Export 2.1…", "2.1 내보내기…")).clicked() {
                    export = Some(true);
                }
                if ui.button("3.0…").clicked() {
                    export = Some(false);
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label(tr("Author", "작성자"));
            let hint = self.issues.author();
            ui.add(egui::TextEdit::singleline(&mut self.issues.author).hint_text(hint).desired_width(140.0));
            let all = tr("All statuses", "모든 상태");
            let filter = &mut self.issues.filter;
            egui::ComboBox::from_id_salt("issue filter")
                .selected_text(if filter.is_empty() { all.to_string() } else { filter.clone() })
                .show_ui(ui, |ui| {
                    ui.selectable_value(filter, String::new(), all);
                    for s in STATUSES {
                        ui.selectable_value(filter, s.to_string(), s);
                    }
                });
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("issue list").max_height(150.0).show(ui, |ui| {
            for t in list.iter().filter(|t| self.issues.filter.is_empty() || t.status == self.issues.filter) {
                let text = format!("[{}] {}", t.status, t.title);
                if ui.selectable_label(self.issues.topic.as_deref() == Some(&t.guid), text).clicked() {
                    self.issues.topic = Some(t.guid.clone());
                    self.issues.view = None;
                    show = t.views.first().cloned();
                }
            }
        });
        let current = list.iter().position(|t| Some(&t.guid) == self.issues.topic.as_ref());
        let mut delete = None;
        let mut snapshot = None;
        if let Some(i) = current {
            ui.separator();
            let author = self.issues.author();
            let selection = self.selection.clone();
            let new_view = self.capture_view(&selection);
            let t = &mut list[i];
            egui::Grid::new("issue fields").num_columns(2).show(ui, |ui| {
                ui.label(tr("Title", "제목"));
                ui.text_edit_singleline(&mut t.title);
                ui.end_row();
                for (label, salt, value, options) in [
                    (tr("Status", "상태"), "issue status", &mut t.status, &STATUSES[..]),
                    (tr("Type", "유형"), "issue type", &mut t.kind, &TYPES[..]),
                    (tr("Priority", "우선순위"), "issue priority", &mut t.priority, &PRIORITIES[..]),
                ] {
                    ui.label(label);
                    egui::ComboBox::from_id_salt(salt).selected_text(value.as_str()).show_ui(ui, |ui| {
                        for o in options {
                            ui.selectable_value(value, o.to_string(), if o.is_empty() { "-" } else { o });
                        }
                    });
                    ui.end_row();
                }
                ui.label(tr("Assigned to", "담당자"));
                ui.text_edit_singleline(&mut t.assignee);
                ui.end_row();
                ui.label(tr("Due date", "기한"));
                ui.add(egui::TextEdit::singleline(&mut t.due).hint_text("2027-01-31T00:00:00Z"));
                ui.end_row();
            });
            ui.label(tr("Description", "설명"));
            ui.text_edit_multiline(&mut t.description);
            if let Some((test, a, b)) = &t.clash {
                let found =
                    self.project.clash_tests.iter().filter(|x| x.name == *test).flat_map(|x| &x.results).find(|r| (r.a, r.b) == (*a, *b));
                ui.label(match found {
                    Some(r) => trf!("Clash: {} / {} ({})", "간섭: {} / {} ({})", test, r.name, r.status.label()),
                    None => trf!("Clash: {test} (result no longer exists)", "간섭: {test} (결과가 없어졌습니다)"),
                });
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Viewpoints", "뷰포인트"));
                for (n, v) in t.views.iter().enumerate() {
                    if ui.selectable_label(self.issues.view.as_deref() == Some(&v.guid), format!("{}", n + 1)).clicked() {
                        show = Some(v.clone());
                    }
                }
                if ui.button(tr("Add", "추가")).clicked() {
                    self.issues.view = Some(new_view.guid.clone());
                    snapshot = Some((t.guid.clone(), new_view.guid.clone()));
                    t.views.push(new_view.clone());
                }
                if let Some(at) = t.views.iter().position(|v| Some(&v.guid) == self.issues.view.as_ref()) {
                    if ui.button(tr("Screenshot", "스크린샷")).clicked() {
                        show = Some(t.views[at].clone());
                        snapshot = Some((t.guid.clone(), t.views[at].guid.clone()));
                    }
                    if ui.selectable_label(self.issues.redline, tr("Redline", "레드라인")).clicked() {
                        self.issues.redline = !self.issues.redline;
                        if self.issues.redline {
                            show = Some(t.views[at].clone());
                        }
                    }
                    if ui.button(tr("Remove", "제거")).clicked() {
                        t.views.remove(at);
                    }
                }
            });
            if let Some(v) = t.views.iter().find(|v| Some(&v.guid) == self.issues.view.as_ref()) {
                for r in v.broken(&self.project) {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 160, 60),
                        trf!("Disconnected: {} / {}", "연결 끊김: {} / {}", r.model, r.guid),
                    );
                }
                if !v.snapshot.is_empty() {
                    if !self.issues.textures.contains_key(&v.guid) {
                        if let Some((w, h, rgba)) = bcf::decode_png(&v.snapshot) {
                            let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                            let handle = ui.ctx().load_texture(v.guid.clone(), image, Default::default());
                            self.issues.textures.insert(v.guid.clone(), handle);
                        }
                    }
                    if let Some(texture) = self.issues.textures.get(&v.guid) {
                        ui.add(egui::Image::new(texture).max_width(ui.available_width().min(380.0)).max_height(200.0));
                    }
                }
            }
            self.issue_extras(ui, &mut list, i);
            let t = &mut list[i];
            ui.separator();
            ui.label(tr("Comments", "주석"));
            for c in &t.comments {
                ui.weak(format!("{} · {}", c.author, c.date));
                ui.label(&c.text);
            }
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut self.issues.comment);
                if ui.add_enabled(!self.issues.comment.trim().is_empty(), egui::Button::new(tr("Add Comment", "주석 추가"))).clicked() {
                    t.comments.push(Comment {
                        guid: bcf::new_guid(),
                        author,
                        date: bcf::now(),
                        text: std::mem::take(&mut self.issues.comment).trim().to_string(),
                        view: self.issues.view.clone().unwrap_or_default(),
                    });
                }
            });
            ui.separator();
            if ui.button(tr("Delete Issue", "이슈 삭제")).clicked() {
                delete = Some(i);
            }
        }
        if let Some(i) = current.filter(|i| list[*i] != self.project.issues[*i]) {
            list[i].modified = bcf::now();
        }
        if let Some(i) = delete {
            list.remove(i);
            (self.issues.topic, self.issues.view) = (None, None);
        }
        if list != self.project.issues {
            self.edit(|p| p.issues = list);
        }
        if let Some(view) = show {
            self.show_issue_view(&view);
        }
        if let Some((topic, view)) = snapshot {
            self.request_snapshot(&topic, &view);
        }
        if create {
            let selection = self.selection.clone();
            let title = trf!("Issue {}", "이슈 {}", self.project.issues.len() + 1);
            self.new_topic(Topic { title, kind: "Issue".into(), ..Topic::default() }, &selection);
        }
        if import {
            self.import_bcf();
        }
        if let Some(version21) = export {
            self.export_bcf(version21);
        }
    }

    fn import_bcf(&mut self) {
        let dialog = rfd::FileDialog::new().add_filter("BCF", &["bcf", "bcfzip"]);
        let Some(path) = dialog.pick_file() else { return };
        let read = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|d| bcf::read(&d, &self.project));
        match read {
            Ok((topics, problems)) => {
                let mut list = self.project.issues.clone();
                let (added, updated, kept) = bcf::merge(&mut list, topics);
                if list != self.project.issues {
                    self.edit(|p| p.issues = list);
                }
                self.issues.textures.clear();
                self.message =
                    trf!("BCF: {added} added, {updated} updated, {kept} unchanged", "BCF: 추가 {added}, 갱신 {updated}, 그대로 {kept}");
                if !problems.is_empty() {
                    let count = problems.len();
                    self.message += &trf!(", {count} unreadable ({})", ", 읽지 못함 {count} ({})", problems[0]);
                }
            }
            Err(e) => self.message = trf!("Import failed: {e}", "가져오기 실패: {e}"),
        }
    }

    fn export_bcf(&mut self, version21: bool) {
        let name = format!("{}.bcf", self.project.name);
        let Some(path) = rfd::FileDialog::new().add_filter("BCF", &["bcf"]).set_file_name(name).save_file() else { return };
        let result = bcf::write(&self.project, &self.project.issues, version21)
            .and_then(|data| std::fs::write(&path, data).map_err(|e| e.to_string()));
        self.message = match result {
            Ok(()) => trf!("Saved: {}", "저장: {}", path.display()),
            Err(e) => trf!("Save failed: {e}", "저장 실패: {e}"),
        };
    }
}
