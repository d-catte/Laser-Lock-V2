use std::fs;
use egui::ScrollArea;
use egui_extras::{Column, TableBuilder};
use wincode::{SchemaRead, SchemaWrite};

#[derive(SchemaWrite, SchemaRead)]
pub struct Entry {
    pub name: String,
    pub id: Option<u64>,
    pub about: String,
}

#[derive(SchemaWrite, SchemaRead)]
pub struct Database {
    pub entries: Vec<Entry>,
    #[wincode(skip)]
    pub to_remove: Vec<usize>,
    #[wincode(skip)]
    pub needs_id: bool, // If the last entry needs an ID
    #[wincode(skip)]
    pub add_user_name: String, // The name of the person about to be added
    #[wincode(skip)]
    pub add_user_notes: String // Additional notes for the person being added
}

impl Database {
    pub fn new() -> Database {
        Database {
            entries: Vec::new(),
            to_remove: Vec::new(),
            needs_id: false,
            add_user_name: String::new(),
            add_user_notes: String::new()
        }
    }

    pub fn from_binary(file_path: &str) -> std::io::Result<Database> {
        let bytes = fs::read(file_path)?;
        let deserialized: Database = wincode::deserialize(&*bytes).unwrap();
        Ok(deserialized)
    }

    pub fn save(&mut self, file_path: &str) -> std::io::Result<()> {
        // Remove incomplete data
        if self.needs_id {
            self.entries.pop();
        }
        
        let serialized = wincode::serialize(self).unwrap();
        fs::write(file_path, serialized)?;
        Ok(())
    }

    pub fn show(&mut self, ui: &mut egui::Ui, total_height: f32) {
        // Remove any entries that were deleted
        for &index in self.to_remove.iter().rev() {
            self.entries.remove(index);
        }
        self.to_remove.clear();

        ScrollArea::vertical()
            .id_salt("left_pane_scroll")
            .max_width(ui.available_width())
            .max_height(total_height)
            .show(ui, |ui| {
                TableBuilder::new(ui)
                    .column(Column::auto().resizable(true))
                    .column(Column::auto().resizable(true))
                    .column(Column::remainder())
                    .header(20.0, |mut header| {
                        header.col(|ui| {
                            ui.heading("User");
                        });
                        header.col(|ui| {
                            ui.heading("ID Inputted");
                        });
                        header.col(|ui| {
                            ui.heading("Remove");
                        });
                    })
                    .body(|mut body| {
                        for (i, entry) in self.entries.iter().enumerate() {
                            body.row(30.0, |mut row| {
                                row.col(|ui| {
                                    ui.label(entry.name.clone());
                                });
                                row.col(|ui| {
                                    if entry.id.is_some() {
                                        ui.label("✓");
                                    } else {
                                        ui.label("X");
                                    }
                                });
                                row.col(|ui| {
                                    if ui.button("Remove").clicked() {
                                        self.to_remove.push(i);
                                    }
                                });
                            });
                        }
                    });
            });

        ui.horizontal_centered(|ui| {
            ui.label("Name: ");
            ui.text_edit_singleline(&mut self.add_user_name);
        });

        ui.horizontal_centered(|ui| {
            ui.label("Notes: ");
            ui.text_edit_singleline(&mut self.add_user_notes);
        });

        if !self.needs_id && ui.button("Add").clicked() {
            let entry = Entry {
                name: self.add_user_name.clone(),
                id: None,
                about: self.add_user_notes.clone(),
            };
            self.entries.push(entry);
            self.add_user_name.clear();
            self.add_user_notes.clear();
            self.needs_id = true;
        }
    }
}

