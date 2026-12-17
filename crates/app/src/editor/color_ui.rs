//! The Color page as the editor lays it out: the shared viewer large on
//! the left, the bar of what is being graded on the right, the tools under
//! them, and the timeline at the bottom with the sound folded into one bar
//! and a dot on graded clips.

use super::Editor;
use crate::color_page;
use crate::timeline_panel;

/// The right column's width.
const BAR_WIDTH: f32 = 300.0;
/// Space between the parts.
const GAP: f32 = 8.0;

impl Editor {
    pub(super) fn color_page_ui(&mut self, ui: &mut egui::Ui) {
        let page = ui.available_rect_before_wrap();
        let held = ui.ctx().input(|i| i.pointer.any_down());
        // A grade left being dragged on a clip no longer graded (the
        // playhead crossed into the next one) becomes its undo step first,
        // so this frame's picture already has it.
        let left = self.document.as_ref().and_then(|d| {
            let seq = d.project().active()?;
            let graded = self
                .color_page
                .graded(seq, &self.selected, self.viewer.playhead, held);
            Some(self.color_page.finish_left_behind(seq, graded))
        });
        for command in left.into_iter().flat_map(|asked| asked.commands) {
            if let Err(err) = self.with_document(|d| d.apply(command)) {
                self.errors.push(&err);
            }
        }
        let Some(p) = self.document.as_ref().map(|d| d.project().clone()) else {
            return;
        };
        let p = &p;
        let Some(seq) = p.active() else { return };
        let graded_id = self
            .color_page
            .graded(seq, &self.selected, self.viewer.playhead, held);
        // Whatever is being dragged, the grade on this page among it
        // (`live_project`), as every page draws it.
        let shown = self.live_project(p);
        let shown_p = shown.as_ref().unwrap_or(p);
        let tools_h = match self.color_page.tool {
            color_page::Tool::Wheels if self.color_page.advanced => 290.0,
            color_page::Tool::Curves => 300.0,
            color_page::Tool::Range | color_page::Tool::Mask => 210.0,
            color_page::Tool::Looks => 220.0,
            _ => 230.0,
        };
        let timeline_h = (page.height() * 0.26).clamp(150.0, 320.0);
        let sizes = ui_kit::layout::metrics(ui.ctx());
        // Dense: the panels a hairline apart.
        let gap = if sizes.dense { sizes.panel_gap } else { GAP };
        let top_h = (page.height() - tools_h - timeline_h - 2.0 * gap).max(200.0);
        let top = egui::Rect::from_min_size(page.min, egui::vec2(page.width(), top_h));
        let bar = egui::Rect::from_min_max(egui::pos2(top.right() - BAR_WIDTH, top.top()), top.max);
        let viewer = egui::Rect::from_min_max(top.min, egui::pos2(bar.left() - gap, top.bottom()));
        let tools = egui::Rect::from_min_size(
            egui::pos2(page.left(), top.bottom() + gap),
            egui::vec2(page.width(), tools_h),
        );
        let timeline = egui::Rect::from_min_max(egui::pos2(page.left(), tools.bottom() + gap), page.max);

        let graded = graded_id.and_then(|id| {
            seq.video_tracks
                .iter()
                .flat_map(|t| t.clips.iter())
                .find(|c| c.id == id)
        });
        let picking = self.color_page.picking_white || self.color_page.picking_range;
        let mut picked: Option<(f32, f32)> = None;
        // The Mask tool's shape, drawn over the picture and moved by a drag.
        let mask = graded.and_then(|c| self.color_page.mask_shown(c));
        let mut mask_moved: Option<(project::Mask, bool)> = None;
        let mask_colour = self.theme.accent;
        // The picture, as it is graded (with what is being dragged).
        let needle = (!self.settings.edit_at_playhead).then_some(seq.edit_needle);
        let display_state = self.display_state(false);
        let away = self.display.away();
        // Split: a viewer of its own shows the picture without its grade
        // on the left of the line.
        let wipe = self.color_page.wipe;
        match (wipe.is_some(), self.color_before.is_some()) {
            (true, false) => self.color_before = Some(self.viewer.second(ui_kit::Slot(2))),
            (false, true) => {
                if let Some(mut before) = self.color_before.take() {
                    before.close();
                }
            }
            _ => {}
        }
        let ungraded = wipe.and_then(|_| self.color_page.ungraded(shown_p, graded_id));
        let (playhead, quality) = (self.viewer.playhead, self.settings.preview_quality);
        let before_viewer = &mut self.color_before;
        let mut wipe_moved = None;
        let wipe_theme = self.theme;
        let mut left = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(viewer)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let viewer_command = self.viewer.ui(
            &mut left,
            &self.theme,
            shown_p,
            &mut self.settings.preview_quality,
            needle,
            top_h,
            &self.shortcuts,
            display_state,
            crate::viewer::Stage { source: None, away },
            |ui, frame, response| {
                // Split: before on the left of the line.
                if let (Some(at), Some(before), Some(ungraded)) = (wipe, before_viewer.as_mut(), &ungraded) {
                    let line = frame.left() + frame.width() * at;
                    let left = egui::Rect::from_min_max(frame.min, egui::pos2(line, frame.bottom()));
                    before.paint_over(ui, frame, left, ungraded, playhead, quality);
                    ui_kit::viewer::caption(ui, &wipe_theme, frame, "Before");
                    let right = egui::Rect::from_min_max(egui::pos2(line, frame.top()), frame.max);
                    if right.width() > 60.0 {
                        let painter = ui.painter_at(right);
                        let galley = painter.layout_no_wrap(
                            "After".to_owned(),
                            egui::FontId::proportional(11.0),
                            wipe_theme.text_secondary,
                        );
                        let pill = egui::Rect::from_min_size(
                            egui::pos2(frame.right() - galley.size().x - 18.0, frame.top() + 6.0),
                            galley.size() + egui::vec2(12.0, 6.0),
                        );
                        painter.rect_filled(
                            pill,
                            pill.height() / 2.0,
                            wipe_theme.viewport.gamma_multiply(0.85),
                        );
                        painter.galley(pill.min + egui::vec2(6.0, 3.0), galley, wipe_theme.text_secondary);
                    }
                    let (moved, _) = ui_kit::viewer::wipe_divider(ui, &wipe_theme, frame, at);
                    if moved != at {
                        wipe_moved = Some(moved);
                    }
                }
                // "Pick white": a click on the picture says where.
                if picking {
                    let hovered = ui.rect_contains_pointer(frame);
                    if hovered {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                    }
                    if response.clicked()
                        && let Some(at) = response.interact_pointer_pos().filter(|at| frame.contains(*at))
                    {
                        picked = Some((
                            (at.x - frame.left()) / frame.width(),
                            (at.y - frame.top()) / frame.height(),
                        ));
                    }
                } else if let Some(mask) = mask {
                    let painter = ui.painter_at(frame);
                    let [edge, feather] = color_page::mask_outline(&mask, frame);
                    painter.add(egui::Shape::line(edge, egui::Stroke::new(1.5, mask_colour)));
                    painter.add(egui::Shape::dashed_line(
                        &feather,
                        egui::Stroke::new(1.0, mask_colour.gamma_multiply(0.6)),
                        4.0,
                        4.0,
                    ));
                    if ui.rect_contains_pointer(frame) {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
                    }
                    if response.dragged() || response.drag_stopped() {
                        let moved = color_page::mask_dragged(&mask, frame, response.drag_delta());
                        mask_moved = Some((moved, response.drag_stopped()));
                    }
                }
            },
        );

        if let Some(err) = self.color_page.look_dialog(ui.ctx(), &self.theme) {
            self.errors.push(&err);
        }
        if let Some(looks) = self.color_page.looks_to_save() {
            let data_dir = self.data_dir.clone();
            drop(self.jobs.submit_write(
                jobs::PoolKind::Analysis,
                jobs::Priority::Interactive,
                "save looks",
                move |_| looks.save(&data_dir),
            ));
        }
        if let Some(moved) = wipe_moved {
            self.color_page.wipe = Some(moved);
        }
        if let Some(before) = self.color_before.as_mut()
            && let Some(err) = before.poll(ui.ctx(), self.settings.preview_quality)
        {
            self.errors.push(&err);
        }
        let mut asked = Vec::new();
        if let (Some(at), Some(clip), Some(sampled)) = (picked, graded, self.viewer.sampled.clone()) {
            asked.push(match self.color_page.picking_range {
                true => self.color_page.pick_range(seq.id, clip, &sampled, at),
                false => self.color_page.pick_white(seq.id, clip, &sampled, at),
            });
        }
        if let (Some((mask, done)), Some(clip)) = (mask_moved, graded) {
            asked.push(self.color_page.drag_mask(seq.id, clip, mask, done));
        }
        let panel = |ui: &mut egui::Ui, rect: egui::Rect| {
            ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            )
        };
        let frame = egui::Frame::new()
            .fill(self.theme.panel)
            .corner_radius(ui_kit::layout::metrics(ui.ctx()).panel_radius)
            .inner_margin(egui::Margin::symmetric(12, 10));
        let mut right = panel(ui, bar);
        frame.show(&mut right, |ui| {
            ui.set_min_size(bar.size() - egui::vec2(24.0, 20.0));
            match graded {
                Some(clip) => asked.push(self.color_page.bar_ui(ui, &self.theme, p, clip, &self.selected)),
                None => {
                    ui.label(egui::RichText::new("Nothing to grade here").strong());
                    ui.label(
                        egui::RichText::new("Select a clip on the timeline, or put the playhead over one.")
                            .color(self.theme.muted),
                    );
                }
            }
            ui.add_space(10.0);
            ui.separator();
            self.color_page
                .scope_ui(ui, &self.theme, self.viewer.sampled.as_ref());
        });
        let mut under = panel(ui, tools);
        frame.show(&mut under, |ui| {
            ui.set_min_size(tools.size() - egui::vec2(24.0, 20.0));
            if let Some(clip) = graded {
                let media = p.media.get(&clip.media);
                asked.push(self.color_page.tools_ui(ui, &self.theme, seq.id, clip, media));
            }
        });

        // The timeline: pictures as clips, the sound folded into one bar.
        timeline_panel::keep_existing(&mut self.selected, seq);
        let (jobs, waveforms, pictures, ctx) = (
            &self.jobs,
            &mut self.waveforms,
            &mut self.pictures,
            ui.ctx().clone(),
        );
        let mut drawn = timeline_panel::drawn(
            shown_p,
            seq,
            &self.selected,
            &self.relink.missing,
            |m, stream| waveforms.get(jobs, &ctx, m, stream),
            |m, stream| pictures.get(jobs, &ctx, m, stream),
        );
        let ready = self.playback_ready(seq);
        timeline_panel::add_to_cache_bar(&mut drawn, &ready);
        timeline_panel::fold_sound(&mut drawn);
        timeline_panel::show_chosen_label(&mut drawn, self.selected_label);
        let length = seq.length().as_secs_f64();
        if !self.fitted {
            self.timeline
                .fit(length, timeline.width() - self.timeline.header_width());
            self.fitted = true;
        }
        let roles = crate::audio_page::roles::offered();
        let data = timeline_panel::data(
            seq,
            &drawn,
            self.viewer.playhead,
            needle,
            self.playback.is_some(),
            &roles,
        );
        let mut bottom = panel(ui, timeline);
        let events = self
            .timeline
            .show(&mut bottom, &self.theme, &data, timeline.size());
        ui.allocate_rect(page, egui::Sense::hover());

        for asked in asked {
            if let Some(status) = asked.status {
                self.status = status;
            }
            for command in asked.commands {
                if let Err(err) = self.with_document(|d| d.apply(command)) {
                    self.errors.push(&err);
                }
            }
        }
        for event in events {
            self.timeline_event(event);
        }
        if let Some(command) = viewer_command {
            self.run_action(command);
        }
    }
}
