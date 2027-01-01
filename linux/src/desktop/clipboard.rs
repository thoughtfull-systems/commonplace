//! Publishes the formats a paste target can choose from on the GTK clipboard.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use commonplace_core::markdown::Id;
use commonplace_core::markdown::clipboard::{self, Fragment, HtmlRefs};
use commonplace_core::{Core, Result};
use gtk::subclass::prelude::ObjectSubclassIsExt;
use gtk::{gdk, glib};
use tokio::sync::OnceCell;

const HTML: &str = "text/html";

pub(crate) fn copy(
    clipboard: &gdk::Clipboard,
    plain: &str,
    markdown: String,
    state: Option<Arc<Core>>,
) -> bool {
    let provider: Provider = glib::Object::new();
    let source = Rc::new(Source {
        markdown,
        state,
        loaded: OnceCell::new(),
    });
    let _ = provider.imp().source.set(source.clone());
    let formats = gdk::ContentProvider::new_union(&[
        provider.upcast(),
        gdk::ContentProvider::for_value(&plain.to_value()),
    ]);
    if clipboard.set_content(Some(&formats)).is_err() {
        return false;
    }
    glib::spawn_future_local(async move {
        source.load().await;
    });
    true
}

pub(crate) async fn read(clipboard: &gdk::Clipboard) -> Option<Fragment> {
    let (stream, _) = clipboard
        .read_future(&[clipboard::MIME], glib::Priority::DEFAULT)
        .await
        .ok()?;
    let mut data = Vec::new();
    loop {
        let bytes = stream
            .read_bytes_future(64 * 1024, glib::Priority::DEFAULT)
            .await
            .ok()?;
        if bytes.is_empty() {
            return gtk::gio::spawn_blocking(move || Fragment::decode(&data).ok())
                .await
                .ok()
                .flatten();
        }
        if data.len() + bytes.len() > clipboard::MAX_BYTES {
            return None;
        }
        data.extend_from_slice(&bytes);
    }
}

struct Source {
    markdown: String,
    state: Option<Arc<Core>>,
    loaded: OnceCell<Arc<Loaded>>,
}

struct Loaded {
    fragment: Fragment,
    titles: HashMap<Id, String>,
}

impl Source {
    async fn load(&self) -> &Arc<Loaded> {
        self.loaded
            .get_or_init(|| async {
                let markdown = self.markdown.clone();
                if let Some(core) = &self.state {
                    let core = core.clone();
                    let source = markdown.clone();
                    if let Ok(Ok((fragment, refs))) =
                        gtk::gio::spawn_blocking(move || core.clipboard_fragment(source)).await
                    {
                        return Arc::new(Loaded {
                            fragment,
                            titles: refs.titles,
                        });
                    }
                }
                Arc::new(Loaded {
                    fragment: Fragment {
                        markdown,
                        images: Vec::new(),
                    },
                    titles: HashMap::new(),
                })
            })
            .await
    }

    async fn data(&self, mime: &str) -> Result<Vec<u8>> {
        let source = self.load().await.clone();
        let refs = HtmlRefs {
            titles: source.titles.clone(),
            images: HashMap::new(),
        };
        let rich = mime == clipboard::MIME;
        gtk::gio::spawn_blocking(move || {
            if rich {
                source.fragment.encode()
            } else {
                Ok(source.fragment.html(refs).into_bytes())
            }
        })
        .await
        .map_err(|_| "Copy interrupted")?
    }
}

glib::wrapper! {
    pub struct Provider(ObjectSubclass<imp::Provider>) @extends gdk::ContentProvider;
}

mod imp {
    use std::cell::OnceCell;
    use std::future::Future;
    use std::pin::Pin;
    use std::rc::Rc;

    use commonplace_core::markdown::clipboard;
    use gtk::gdk::subclass::prelude::*;
    use gtk::prelude::*;
    use gtk::{gdk, gio, glib};

    use super::{HTML, Source};

    #[derive(Default)]
    pub struct Provider {
        pub(super) source: OnceCell<Rc<Source>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Provider {
        const NAME: &'static str = "CommonplaceClipboardProvider";
        type Type = super::Provider;
        type ParentType = gdk::ContentProvider;
    }

    impl ObjectImpl for Provider {}

    impl ContentProviderImpl for Provider {
        fn formats(&self) -> gdk::ContentFormats {
            gdk::ContentFormats::new(&[HTML, clipboard::MIME])
        }

        fn storable_formats(&self) -> gdk::ContentFormats {
            self.formats()
        }

        fn write_mime_type_future(
            &self,
            mime_type: &str,
            stream: &gio::OutputStream,
            priority: glib::Priority,
        ) -> Pin<Box<dyn Future<Output = std::result::Result<(), glib::Error>> + 'static>> {
            let mime_type = mime_type.to_owned();
            let source = self.source.get().cloned();
            let stream = stream.clone();
            Box::pin(async move {
                let source = source.expect("clipboard source set before publishing");
                let data = source.data(&mime_type).await.map_err(|error| {
                    glib::Error::new(gio::IOErrorEnum::Failed, &error.to_string())
                })?;
                let (_, _, error) = stream
                    .write_all_future(data, priority)
                    .await
                    .map_err(|(_, e)| e)?;
                error.map_or(Ok(()), Err)
            })
        }
    }
}
