// 仅用于测基线：最小的 eframe/glow 窗口，不含任何业务代码
struct Base;

impl eframe::App for Base {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let _ = ui.label("base");
    }
}

fn main() -> eframe::Result<()> {
    let opt = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([270.0, 270.0])
            .with_decorations(false)
            .with_transparent(true),
        ..Default::default()
    };
    eframe::run_native("minbase", opt, Box::new(|_cc| Ok(Box::new(Base))))
}
