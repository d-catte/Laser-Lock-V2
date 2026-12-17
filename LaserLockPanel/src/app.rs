use crate::database::Database;
use egui::ScrollArea;

pub const DATABASE_PATH: &str = "./users.bin";

pub struct App {
    database: Database,
    logs: Vec<String>,
    new_member_name: String,
}

impl Default for App {
    fn default() -> Self {
        Self {
            database: if let Ok(db) = Database::from_binary(DATABASE_PATH) {
                db
            } else {
                Database::new()
            },
            logs: Vec::new(),
            new_member_name: String::new(),
        }
    }
}

impl App {
    /// Called once before the first frame.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // This is also where you can customize the look and feel of egui using
        // `cc.egui_ctx.set_visuals` and `cc.egui_ctx.set_fonts`.
        Default::default()
    }
}

impl eframe::App for App {
    /// Called each time the UI needs repainting, which may be many times per second.
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("top_panel").show(ui, |ui| {
            // Toolbar
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("Save", |ui| {
                    // Saves to the lockbox's flash storage via WiFi
                    if ui.button("To Device").clicked() {

                    }

                    ui.add_space(16.0);

                    // Saves to the PC's database
                    if ui.button("To PC").clicked() {

                    }
                });
                egui::widgets::global_theme_preference_buttons(ui);
            });
        });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Laser Lock");

            let total_height = ui.available_height();

            let start_pos = ui.cursor().min;

            // Split total UI in half
            ui.columns(2, |columns| {

                // Left pane
                columns[0].vertical(|ui| {
                    ui.heading("Left Pane");
                    self.database.show(ui, total_height);
                });

                // Right pane
                columns[1].vertical(|ui| {
                    ui.heading("Right Pane");
                    ScrollArea::vertical()
                        .id_salt("right_pane_scroll")
                        .max_width(ui.available_width())
                        .max_height(total_height)
                        .show(ui, |ui| {
                            for i in 0..50 {
                                ui.add_sized(
                                    [ui.available_width(), 20.0],
                                    egui::Label::new(format!("Right item number {i}"))
                                );
                            }
                        });
                });
            });


            // Draw separator
            let item_spacing_x = ui.spacing().item_spacing.x;
            let column_width = (ui.available_width() - item_spacing_x) / 2.0;
            let separator_x = start_pos.x + column_width + (item_spacing_x / 2.0);
            let top_point = egui::pos2(separator_x, start_pos.y);
            let bottom_point = egui::pos2(separator_x, start_pos.y + total_height);
            ui.painter().line_segment(
                [top_point, bottom_point],
                ui.visuals().widgets.noninteractive.bg_stroke,
            );
        });
    }
}