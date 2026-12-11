//! The sidebar from `apps/takeflow/ui/index.html`: recording folder, session gap,
//! name template, the ffprobe status and the automation (MCP) card, as glass
//! cards.
//!
//! The automation card is collapsed by default and shows the client config for
//! `takeflow-mcp`, the server that ships beside this executable.

use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Ui};
use takeflow_core::{NumberingScope, GAP_CHOICES, GAP_NONE};

use crate::format;
use crate::motion;
use crate::state::{Library, LibraryView};
use crate::theme;

const TOKENS: [&str; 11] = ["{n}", "{nn}", "{fps}", "{duration}", "{resolution}", "{codec}", "{date}", "{time}", "{session}", "{title}", "{game}"];

pub fn show(ui: &mut Ui, library: &mut Library, backdrop: &str) {
    // The sidebar is taller than the window at the default 1180x680. Egui's own
    // bar is painted from widget visuals this window never uses, so it drew as a
    // bright strip; the hint below is painted in the same glass style instead.
    let output = egui::ScrollArea::vertical()
        .id_salt("takeflow-sidebar")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 12.0);
            ui.set_width(ui.available_width());

            folder_card(ui, library);
            gap_card(ui, library);
            view_card(ui, library);
            template_card(ui, library);
            probe_card(ui, library);
            mcp_card(ui, library);
            about_card(ui, library);
            footer(ui, backdrop);
        });

    scroll_hint(ui, &output);
}

/// Where the sidebar is scrolled to, as a thin handle in the right margin.
fn scroll_hint(ui: &Ui, output: &egui::scroll_area::ScrollAreaOutput<()>) {
    let viewport = output.inner_rect.height();
    let content = output.content_size.y;
    if content <= viewport + 1.0 {
        return;
    }

    let track = output.inner_rect;
    let travel = track.height() - (track.height() * viewport / content).max(28.0);
    let progress = (output.state.clamped_offset().y / (content - viewport)).clamp(0.0, 1.0);
    let handle = Rect::from_min_size(pos2(track.right() - 3.0, track.top() + progress * travel), vec2(3.0, (track.height() * viewport / content).max(28.0)));
    ui.painter().rect_filled(handle, CornerRadius::same(2), Color32::from_white_alpha(46));
}

fn folder_card(ui: &mut Ui, library: &mut Library) {
    let outer = theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        theme::panel_label(ui, "RECORDING FOLDER");
        ui.add_space(8.0);

        let title = library.folder.as_deref().map(format::folder_label).unwrap_or_else(|| "Choose folder".to_string());
        let path = library.folder.as_deref().map(format::native_path).unwrap_or_else(|| "Point Takeflow at a folder of recordings".to_string());
        if theme::folder_block(ui, &title, &path) {
            if let Some(picked) = pick_folder() {
                library.set_folder(picked);
            }
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let enabled = library.folder.is_some() && !library.scanning;
            if theme::button(ui, "Rescan", theme::Kind::Ghost, true, enabled) {
                library.start_scan();
            }
            ui.add_space(4.0);

            let meta = if library.scanning {
                if library.probed > 0 {
                    format!("probing {}…", library.probed)
                } else {
                    "scanning…".to_string()
                }
            } else if library.folder.is_some() {
                format!("{} videos", library.recordings.len())
            } else {
                "not scanned".to_string()
            };
            ui.label(RichText::new(meta).size(10.5).color(theme::FAINT));
        });

        // Recent folders, newest first. The open one is left out because the
        // block above already is it; a click switches back without a picker.
        let recents: Vec<String> = library
            .settings
            .recent_folders
            .iter()
            .filter(|path| library.folder.as_deref().is_none_or(|open| takeflow_core::folder_key(open) != takeflow_core::folder_key(path.as_str())))
            .cloned()
            .collect();
        if !recents.is_empty() {
            ui.add_space(10.0);
            theme::panel_label(ui, "RECENT");
            ui.add_space(6.0);
            for path in recents.iter().take(takeflow_core::RECENT_LIMIT) {
                if recent_row(ui, path) {
                    library.set_folder(path.clone());
                }
            }
        }
    });

    theme::inset_highlight(ui.painter(), outer.response.rect);
}

fn gap_card(ui: &mut Ui, library: &mut Library) {
    let outer = theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        theme::panel_label(ui, "SESSION GAP");
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for gap in GAP_CHOICES {
                if theme::chip(ui, &format!("{gap} min"), library.gap == gap) {
                    library.set_gap(gap);
                }
            }
            // No gap at all: nothing is grouped into sessions, so every take is
            // listed on its own.
            if theme::chip(ui, "None", library.gap == GAP_NONE) {
                library.set_gap(GAP_NONE);
            }
        });

        // The folder's own timestamps usually show where one run ends and the
        // next begins, so the guess is offered as a chip rather than made for
        // the user.
        if let Some(suggested) = takeflow_core::suggest_gap(&library.recordings) {
            if suggested != library.gap {
                ui.add_space(8.0);
                if theme::chip(ui, &format!("Looks like {suggested} min"), false) {
                    library.set_gap(suggested);
                }
            }
        }

        ui.add_space(9.0);
        let sentence = if library.gap == GAP_NONE {
            "Every take is a session of its own. Nothing is grouped by capture time.".to_string()
        } else {
            format!("A new session starts when two takes are more than {} minutes apart.", library.gap)
        };
        theme::paragraph(ui, &sentence, FontId::proportional(11.0), theme::MUTED, 16.0);
        // A folder keeps its own gap, so the choice does not silently change
        // every other folder the app might open later.
        if library.folder.is_some() {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new("Saved for this folder, not the others.").size(10.0).color(theme::FAINT)).truncate());
        }
    });

    theme::inset_highlight(ui.painter(), outer.response.rect);
}

fn view_card(ui: &mut Ui, library: &mut Library) {
    let outer = theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        theme::panel_label(ui, "GROUP BY");
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            if theme::chip(ui, "Sessions", library.view == LibraryView::Sessions) {
                library.set_view(LibraryView::Sessions);
            }
            if theme::chip(ui, "Game or app", library.view == LibraryView::Apps) {
                library.set_view(LibraryView::Apps);
            }
            if theme::chip(ui, "None", library.view == LibraryView::None) {
                library.set_view(LibraryView::None);
            }
        });

        ui.add_space(9.0);
        let text = if library.view == LibraryView::None {
            "Every take in one list, in the order it was captured. Nothing is grouped, so sessions and games do not split the folder up.".to_string()
        } else {
            let named: usize = library.apps.iter().filter(|group| !group.is_unknown()).map(|group| group.recordings.len()).sum();
            if named > 0 {
                format!(
                    "{named} of {} takes name their game or app. Takeflow reads the clip's title tag, then the file name; a recorder's numbered default carries neither.",
                    library.recordings.len()
                )
            } else {
                "Takeflow reads the game from the clip's title tag, then the file name. ShadowPlay, Medal and Outplayed names carry it; a recorder's numbered default does not.".to_string()
            }
        };
        theme::paragraph(ui, &text, FontId::proportional(11.0), theme::MUTED, 16.0);
    });

    theme::inset_highlight(ui.painter(), outer.response.rect);
}

fn template_card(ui: &mut Ui, library: &mut Library) {
    let outer = theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        theme::panel_label(ui, "NAME TEMPLATE");
        ui.add_space(4.0);
        template_scope(ui, library);
        ui.add_space(8.0);

        let response = template_input(ui, &mut library.template);
        if response.changed() {
            library.template_edited();
        }

        if !library.template.contains("{n}") {
            ui.add_space(6.0);
            ui.label(RichText::new("Include {n} so every take gets a unique number.").size(10.5).color(theme::WARN));
        }

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for token in TOKENS {
                if theme::mono_chip(ui, token, false) {
                    library.token_inserted(token);
                }
            }
        });

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(16.0, 8.0);
            if theme::radio(ui, "Number across folder", library.numbering == NumberingScope::Global) {
                library.set_numbering(NumberingScope::Global);
            }
            if theme::radio(ui, "Restart per session", library.numbering == NumberingScope::Session) {
                library.set_numbering(NumberingScope::Session);
            }
        });
        if library.folder.is_some() && !library.editing_global {
            ui.add_space(6.0);
            ui.label(RichText::new("Saved for this folder.").size(10.0).color(theme::FAINT));
        }
    });

    theme::inset_highlight(ui.painter(), outer.response.rect);
}

/// Which template the box below is: the open folder's own, or the global one.
/// With a folder open, the global template is one click away instead of the
/// next keystroke silently becoming that folder's preset.
fn template_scope(ui: &mut Ui, library: &mut Library) {
    let preset = library.template_is_preset();
    let folder = library.folder.as_deref().map(format::folder_label);
    let (text, color) = if library.editing_global {
        match &folder {
            Some(folder) if preset => (format!("Global template · {folder} keeps its own names"), theme::OK),
            Some(folder) => (format!("Global template · used by {folder}"), theme::OK),
            None => ("Global template".to_string(), theme::OK),
        }
    } else {
        match (&folder, preset) {
            (Some(folder), true) => (format!("Saved for {folder}"), theme::OK),
            (Some(_), false) => ("Global template (no names saved for this folder)".to_string(), theme::FAINT),
            (None, _) => ("Global template".to_string(), theme::FAINT),
        }
    };

    // The scope line gets the full width, so a long folder name cannot run
    // under the buttons; they sit on the next row.
    ui.add(egui::Label::new(RichText::new(text).size(10.0).color(color)).truncate());
    if folder.is_none() {
        return;
    }

    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if library.editing_global {
            if theme::button(ui, "Back to folder", theme::Kind::Ghost, true, true) {
                library.edit_folder_template();
            }
        } else {
            if library.folder_has_preset() && theme::button(ui, "Use global", theme::Kind::Ghost, true, true) {
                library.use_global_template();
            }
            if theme::button(ui, "Edit global", theme::Kind::Ghost, true, true) {
                library.edit_global_template();
            }
        }
    });

    // The button drops the whole preset, not just its names, so say so before
    // it is clicked and a saved gap or numbering quietly changes.
    if library.folder_has_preset() && !library.editing_global && library.use_global_clears_scope() {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new("Use global also clears this folder's gap and numbering.").size(10.0).color(theme::FAINT)).truncate());
    }
}

fn probe_card(ui: &mut Ui, library: &mut Library) {
    let outer = theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            theme::panel_label(ui, "FFPROBE");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (text, color) = if library.probe.available {
                    ("ready", theme::OK)
                } else if library.probe.error.is_some() {
                    ("missing", theme::BAD)
                } else {
                    ("checking", theme::MUTED)
                };
                ui.label(RichText::new(text).size(10.0).color(color).strong());
            });
        });

        ui.add_space(6.0);
        let detail = library.probe.path.clone().or_else(|| library.probe.error.clone()).unwrap_or_else(|| "Checking for ffprobe…".to_string());
        theme::paragraph(ui, &detail, FontId::monospace(10.5), theme::FAINT, 15.0);

        ui.add_space(8.0);
        if theme::button(ui, "Locate ffprobe…", theme::Kind::Ghost, true, true) {
            if let Some(picked) = pick_ffprobe() {
                library.use_ffprobe(picked);
            }
        }
    });

    theme::inset_highlight(ui.painter(), outer.response.rect);
}

fn mcp_card(ui: &mut Ui, library: &mut Library) {
    let outer = theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;

        // `.section-toggle`: the whole row is the button, with a + / − on the right.
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::click());
        let painter = ui.painter();
        let color = if response.hovered() { theme::INK } else { theme::MUTED };
        let label = painter.layout_no_wrap("Automation endpoint".to_owned(), FontId::proportional(12.0), color);
        painter.galley(pos2(rect.left(), rect.center().y - label.size().y / 2.0), label, color);
        let sign = painter.layout_no_wrap(if library.mcp_open { "−" } else { "+" }.to_owned(), FontId::proportional(12.0), color);
        painter.galley(pos2(rect.right() - sign.size().x, rect.center().y - sign.size().y / 2.0), sign, color);
        if response.clicked() {
            library.toggle_mcp();
        }

        if !library.mcp_open {
            return;
        }

        ui.add_space(9.0);
        theme::paragraph(
            ui,
            "Add Takeflow to any MCP client (Claude Desktop, Cursor, VS Code) to scan, preview and rename with the same safety rules.",
            FontId::proportional(11.0),
            theme::MUTED,
            16.0,
        );

        ui.add_space(8.0);
        theme::code_block(ui, library.mcp_snippet.as_deref().unwrap_or("…"));

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if theme::button(ui, "Copy config", theme::Kind::Ghost, true, true) {
                if let Some(snippet) = library.mcp_snippet.clone() {
                    ui.ctx().copy_text(snippet);
                    library.notice("MCP config copied.", false);
                }
            }
            if theme::button(ui, "Open data folder", theme::Kind::Ghost, true, true) {
                library.open_data_folder();
            }
        });
    });

    theme::inset_highlight(ui.painter(), outer.response.rect);
}

fn about_card(ui: &mut Ui, library: &mut Library) {
    let outer = theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;

        ui.horizontal(|ui| {
            theme::panel_label(ui, "ABOUT");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::button(ui, "Copy diagnostics", theme::Kind::Ghost, true, true) {
                    let diagnostics = library.diagnostics();
                    ui.ctx().copy_text(diagnostics);
                    library.notice("Diagnostics copied to the clipboard.", false);
                }
                // The switch every transition in the window reads. Saved with the
                // rest of the settings, so it survives a restart.
                let label = if library.settings.reduce_motion { "Motion · off" } else { "Motion · full" };
                if theme::button(ui, label, theme::Kind::Ghost, true, true) {
                    library.set_reduce_motion(!library.settings.reduce_motion);
                }
            });
        });

        ui.add_space(6.0);
        ui.label(RichText::new(format!("Takeflow {}", crate::VERSION)).size(12.5).color(theme::INK));

        ui.add_space(4.0);
        let probe = library.probe.path.clone().unwrap_or_else(|| "ffprobe not found".to_string());
        theme::paragraph(ui, &format!("ffprobe · {probe}"), FontId::monospace(10.0), theme::FAINT, 14.0);
    });

    theme::inset_highlight(ui.painter(), outer.response.rect);
}

fn footer(ui: &mut Ui, backdrop: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    let painter = ui.painter();
    theme::tracked(painter, rect.left_top() + vec2(2.0, 2.0), "Names only · contents never touched", FontId::proportional(10.0), theme::FAINT, 0.1);
    theme::tracked(painter, rect.left_top() + vec2(2.0, 16.0), &format!("backdrop · {backdrop}"), FontId::proportional(10.0), theme::FAINT, 0.1);
}

/// `.template-input`, with the same dark field and accent focus ring.
fn template_input(ui: &mut Ui, value: &mut String) -> egui::Response {
    theme::input(ui, value)
}

/// One recent folder: its own name, with the full path on hover so two folders
/// that end in the same name are still tellable apart.
fn recent_row(ui: &mut Ui, path: &str) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
    let response = response.on_hover_text(format::native_path(path));
    let hover = motion::on(ui, response.id, response.hovered(), motion::MICRO);
    let painter = ui.painter();
    if hover > 0.01 {
        painter.rect_filled(motion::pop(rect, hover * 0.5), CornerRadius::same(8), Color32::from_white_alpha((14.0 * hover) as u8));
    }
    let label = format::folder_label(path);
    let galley = theme::single_line(painter, &label, FontId::proportional(11.5), theme::INK, width - 12.0);
    painter.galley(pos2(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0), galley, theme::INK);
    response.clicked()
}

fn pick_folder() -> Option<String> {
    rfd::FileDialog::new().set_title("Choose your recording folder").pick_folder().map(|path| path.to_string_lossy().to_string())
}

fn pick_ffprobe() -> Option<String> {
    let dialog = rfd::FileDialog::new().set_title("Locate ffprobe");
    #[cfg(windows)]
    let dialog = dialog.add_filter("ffprobe", &["exe"]);
    dialog.pick_file().map(|path| path.to_string_lossy().to_string())
}
