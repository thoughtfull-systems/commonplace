# Commonplace Web Clipper

Click the toolbar button on a web article in Firefox on Linux. The extension uses Defuddle to extract the page and saves editable Markdown, the source URL, authors, publication date when available, and local image attachments. Commonplace opens the local library if necessary. Look in **Memos** in the Linux device’s default space. Web clips skip Inbox.

## Clip a YouTube video

Open a video or Short in Firefox on Linux and click the clipper. The clipper tries to read captions and may expand the description or open YouTube’s transcript panel. Leave the video open until the badge changes. Watch pages, Shorts and `youtu.be` links are supported.

Find the clip in **Memos** as an editable article. Commonplace keeps the original URL, title, channel, publication date and description when available. Search for a phrase from the transcript, then open **Preview** and select a timestamp. For example, **1:02:03** opens the video at 3,723 seconds. The transcript syncs as Markdown and remains searchable offline. Playback opens YouTube and requires a connection.

If the clipper can’t read timed captions, it saves the video details, marks the missing transcript in the note and shows **!** on the toolbar. Hover over the button for details. If you can see captions on YouTube, try opening **Show transcript** before clipping.

## Save a PDF

Open the PDF itself in a Firefox tab on Linux and click the clipper. A **?** badge means Firefox may need permission to download it. Click again and approve access for that site. A **✓** means the file is saved. The clipper uses the document's web address even when the URL has no `.pdf` extension.

Open the file in **Memos**. The note keeps the original PDF bytes, a link to the source and space for your Markdown. Read and highlight it in the built-in PDF viewer on Linux or Android. Sync and offline access follow the space’s ordinary attachment settings.

The clipper downloads up to 32 MiB per PDF over HTTP or HTTPS without cookies. If the site requires a login or the file is larger, download it, open the downloaded PDF in Firefox and click the clipper.

For a local PDF, click the same button while the tab address starts with `file:///` and the filename ends in `.pdf`. The Linux native host copies the file directly into your library. This skips the web download limit and keeps the original filename. The full local path stays out of the synced note. You can remove the original after the **✓** appears.

## Try a development build

From the repository root, enter the development environment and run

```sh
devenv shell
cargo build --locked -p commonplace
python3 firefox/register.py target/debug/commonplace
npm --prefix firefox ci
npm --prefix firefox run build
```

In Firefox 140 or newer, open `about:debugging#/runtime/this-firefox`, click **Load Temporary Add-on**, then select `firefox/dist/manifest.json`. Pin the clipper to the toolbar. Temporary add-ons last until Firefox restarts. After rebuilding the extension, click **Reload** on the debugging page. Quit a running older Commonplace instance once before the first capture.

The registration helper creates a launcher and manifest in `~/.mozilla/native-messaging-hosts`. Run it again if you move the executable. For a production build, pass the production executable to the helper and build with `COMMONPLACE_CLIPPER_CHANNEL=production npm --prefix firefox run build`. Each extension can contact only its matching host.

## Nix packages

The Linux desktop package includes the native host. For NixOS with a Firefox package that supports native messaging, include the matching desktop package in `programs.firefox.nativeMessagingHosts.packages`. For a local installation, run the registration helper against the executable in a persistent desktop installation. The production and development packages have distinct Firefox IDs.

```sh
nix build .#commonplace-web-clipper-dev
# result/commonplace-web-clipper-dev.xpi
nix build .#commonplace-web-clipper
# result/commonplace-web-clipper.xpi
```

These builds produce unsigned XPIs. Use **Load Temporary Add-on** to try either package. A permanent installation in standard Firefox requires signing.

## Reading a clip

- **✓** means saved. **!** means the clip was saved with missing images or a missing transcript. **×** means capture failed. Hover over the button to see the details.
- Some sites host images on a separate domain. In the extension’s preferences, choose **Allow image downloads** to let the clipper fetch those images without cookies. The clipper suggests this setting only when a download from another site fails and it lacks access to that site.
- If a bare image filename fails, the clipper retries in the directory shared by at least two other photos from the article on the same site. If an image is unavailable or too large, its text or a link to the original stays in the article. The preview reads saved attachments through Commonplace.
- Each clip can contain up to 1 MiB of article text and 64 images, up to 8 MiB each and 32 MiB combined. Repeated uses of an image share a single attachment.
- Open the article in **Memos** on either paired device. **Preview** displays the pictures inline. On Android’s default on-demand setting, open the preview while a paired device with the pictures is reachable. For automatic offline copies choose **Full copy** for the space.
- Select a picture to open its note. Choose **Make standalone image** to keep it independently of the article. Other captured images travel with the article and stay out of the ordinary file list and spaced review.
- Firefox uses the Linux native host for capture. The Android client reads and edits paired clips. Sharing a URL as text to Android continues to open Quick Capture.

## Test

```sh
COMMONPLACE_TEST_CLI="$PWD/target/debug/commonplace" npm --prefix firefox test
```

This builds the development extension, runs a local fixture site in headless Firefox with an isolated profile, and checks the saved article, images, PDFs and YouTube transcripts in a disposable library. Video fixtures cover caption tracks, loaded and delayed transcript panels, and unavailable captions without contacting YouTube. It drops the first native reply for each capture to check retry behavior. Omit the environment variable for the extension-only test. Set `FIREFOX` to select another Firefox executable.
