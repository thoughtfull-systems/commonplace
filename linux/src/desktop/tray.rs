//! StatusNotifierItem for Waybar and compatible panels.
use super::*;
use gtk::gdk_pixbuf::Pixbuf;
use ksni::{TrayMethods, menu::StandardItem};
use std::sync::LazyLock;

// Cargo builds and uninstalled Nix packages have no entry in the panel's
// icon theme. Send the artwork directly, including on HiDPI displays.
// Regenerate with: rsvg-convert -w 64 -h 64 linux/data/commonplace.svg -o linux/data/tray.png
static ICON: LazyLock<ksni::Icon> = LazyLock::new(|| {
    let image = Pixbuf::from_read(&include_bytes!("../../data/tray.png")[..])
        .expect("valid embedded Commonplace tray PNG");
    let mut data = image.read_pixel_bytes().to_vec();
    // StatusNotifierItem uses network-order ARGB, GdkPixbuf uses RGBA.
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.rotate_right(1);
    }
    ksni::Icon {
        width: image.width(),
        height: image.height(),
        data,
    }
});

struct Tray(mpsc::Sender<String>);

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        APP_ID.into()
    }
    fn title(&self) -> String {
        TITLE.into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![ICON.clone()]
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

#[test]
fn tray_supplies_transparent_argb_without_an_icon_theme() {
    use ksni::Tray as _;

    let tray = Tray(mpsc::channel().0);
    assert!(tray.icon_name().is_empty());
    let icons = tray.icon_pixmap();
    let icon = &icons[0];
    assert_eq!(icon.data.len(), (icon.width * icon.height * 4) as usize);
    assert_eq!(icon.data[0], 0);
    // The opaque orange bookmark also checks the channel order.
    assert!(icon.data.as_chunks::<4>().0.contains(&[255, 237, 175, 109]));
}

pub(super) fn start(tx: mpsc::Sender<String>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        // A desktop without a tray can still use the CLI and application shortcuts.
        if let Ok(_tray) = Tray(tx).spawn().await {
            std::future::pending::<()>().await;
        }
    })
}
