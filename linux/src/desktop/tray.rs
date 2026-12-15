//! StatusNotifierItem for Waybar and compatible panels.
use super::*;
use ksni::{TrayMethods, menu::StandardItem};

struct Tray(mpsc::Sender<String>);

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        APP_ID.into()
    }
    fn title(&self) -> String {
        TITLE.into()
    }
    fn icon_name(&self) -> String {
        APP_ID.into()
    }
    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.0.send("open".into());
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        [
            ("Quick capture", "capture"),
            ("Open Commonplace", "open"),
            ("Quit", "stop"),
        ]
        .into_iter()
        .map(|(label, command)| {
            StandardItem {
                label: label.into(),
                activate: Box::new(move |tray: &mut Self| {
                    let _ = tray.0.send(command.into());
                }),
                ..StandardItem::default()
            }
            .into()
        })
        .collect()
    }
}

pub(super) fn start(tx: mpsc::Sender<String>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        // A desktop without a tray can still use the CLI and application shortcuts.
        if let Ok(_tray) = Tray(tx).spawn().await {
            std::future::pending::<()>().await;
        }
    })
}
