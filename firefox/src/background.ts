import { fetchAsset, type Asset } from "./assets";
import type { Capture, ImageReference, TabContent } from "./content";

declare const COMMONPLACE_NATIVE_HOST: string;

const active = new Set<number>();
// Firefox needs a fresh toolbar gesture for a site permission request.
const retryPdf = new Map<number, string>();
browser.tabs.onRemoved.addListener((id) => retryPdf.delete(id));
browser.tabs.onUpdated.addListener((id, changes) => {
  if (changes.status === "loading") retryPdf.delete(id);
});
const maxImageBytes = 8 * 1024 * 1024;
const maxImagePixels = 16 * 1024 * 1024;
const maxImages = 64;
const maxTotalBytes = 32 * 1024 * 1024;

async function imageBytes(
  tabId: number, origin: string, url: string, maxBytes: number, timeout: number,
): Promise<Uint8Array<ArrayBuffer>> {
  let bytes: Uint8Array<ArrayBuffer>;
  if (new URL(url).origin === origin) {
    const [injected] = await browser.scripting.executeScript<
      [string, number, number, string],
      Promise<Asset>
    >({
      args: [url, maxBytes, timeout, origin],
      func: fetchAsset,
      target: { tabId },
    });
    if (!injected?.result) throw new Error("Image unavailable.");
    bytes = (await injected.result).bytes;
  } else {
    bytes = (await fetchAsset(url, maxBytes, timeout)).bytes;
  }

  // Check the decoded image, not the site's MIME declaration. Convert other
  // browser-readable formats (e.g. AVIF) to a portable PNG.
  const bitmap = await createImageBitmap(new Blob([bytes]));
  try {
    if (bitmap.width > 8192 || bitmap.height > 8192 || bitmap.width * bitmap.height > maxImagePixels) {
      throw new Error("Image dimensions are too large.");
    }
    const signature = String.fromCharCode(...bytes.subarray(0, 12));
    if (/^\x89PNG\r\n\x1a\n|^\xff\xd8\xff|^GIF8[79]a|^RIFF....WEBP/s.test(signature)) return bytes;
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const drawing = canvas.getContext("2d");
    if (!drawing) throw new Error("Unable to convert image.");
    drawing.drawImage(bitmap, 0, 0);
    const converted = await canvas.convertToBlob({ type: "image/png" });
    if (converted.size > maxBytes) throw new Error("Converted image is too large.");
    return new Uint8Array(await converted.arrayBuffer());
  } finally {
    bitmap.close();
  }
}

function base64(bytes: Uint8Array): string {
  const chunks: string[] = [];
  for (let offset = 0; offset < bytes.length; offset += 8192) {
    chunks.push(String.fromCharCode(...bytes.subarray(offset, offset + 8192)));
  }
  return btoa(chunks.join(""));
}

function fallback({ alt, url }: ImageReference): string {
  const label = (alt || "Source image").replace(/[\x21-\x2f\x3a-\x40\x5b-\x60\x7b-\x7e]/g, "\\$&");
  return /^https?:/.test(url) ? `[${label}](<${url.replaceAll(">", "%3E")}>)` : label;
}

async function collect(tabId: number, capture: Capture) {
  const images: { data: string }[] = [];
  const body: (string | { alt: string; image: number })[] = [];
  const seen = new Map<string, number | null>();
  let available = maxTotalBytes;
  let missed = 0;
  let needsAccess = false;
  let textBytes = 0;
  const deadline = Date.now() + 20_000;
  const origin = new URL(capture.url).origin;
  const encoder = new TextEncoder();
  for (const part of capture.parts) {
    if (typeof part === "string") {
      body.push(part);
      textBytes += encoder.encode(part).length;
      continue;
    }
    let index: number | null = null;
    for (const url of [part.url, part.fallbackUrl]) {
      if (!url) continue;
      if (seen.has(url)) {
        index = seen.get(url) ?? null;
        if (index !== null) break;
        continue;
      }
      const remaining = deadline - Date.now();
      if (images.length < maxImages && available > 0 && remaining > 0) {
        try {
          const bytes = await imageBytes(
            tabId,
            origin,
            url,
            Math.min(available, maxImageBytes),
            Math.min(remaining, 8000),
          );
          index = images.length;
          images.push({ data: base64(bytes) });
          available -= bytes.length;
        } catch {
          const source = new URL(url);
          if (!needsAccess && source.origin !== origin && /^https?:$/.test(source.protocol)) {
            const pattern = `${source.protocol}//${source.hostname}/*`;
            needsAccess = !(await browser.permissions.contains({ origins: [pattern] }).catch(() => true));
          }
        }
      }
      seen.set(url, index);
      if (index !== null) break;
    }
    if (index === null) {
      const link = fallback(part);
      body.push(link);
      textBytes += encoder.encode(link).length;
      missed++;
    } else {
      body.push({ alt: part.alt, image: index });
      textBytes += encoder.encode(part.alt).length + 32;
    }
  }
  if (textBytes > 1024 * 1024) throw new Error("Article text exceeds 1 MiB.");
  return { body, images, missed, needsAccess };
}

function pdfSource(address?: string): string | undefined {
  if (!address) return;
  let url = new URL(address);
  // The standalone PDF.js extension wraps the document URL in its viewer URL.
  if (url.protocol === "moz-extension:" && url.pathname.endsWith("/web/viewer.html")) {
    const file = url.searchParams.get("file");
    if (!file || !URL.canParse(file)) return;
    const document = new URL(file);
    if (!document.hash) document.hash = url.hash;
    url = document;
  }
  if (/^https?:$/.test(url.protocol) && !url.username && !url.password) return url.href;
}

function pdfAccess(url: URL) {
  return { origins: [`${url.protocol}//${url.hostname}/*`] };
}

async function readTab(tab: browser.tabs.Tab, tabId: number): Promise<TabContent> {
  // Firefox protects the built-in PDF viewer from content scripts. Its web
  // address can still be read on a toolbar click, even without a .pdf suffix.
  const [injected] = await browser.scripting.executeScript<[], TabContent>({
    files: ["content.js"], target: { tabId },
  }).catch(() => []);
  if (injected?.result) return injected.result;
  if (injected?.error) throw new Error(injected.error.message);
  const url = pdfSource(tab.url);
  if (!url) throw new Error("Open an article or a web PDF in Firefox.");
  return { pdf: true, url };
}

function pdfTitle(asset: Asset, tabTitle?: string) {
  // Download endpoints often have no filename in their URL. Prefer the
  // server's UTF-8 filename, then a plain filename or the final URL.
  const header = asset.disposition ?? "";
  const encoded = /(?:^|;)\s*filename\*\s*=\s*UTF-8'[^']*'([^;]+)/i.exec(header);
  const plain = /(?:^|;)\s*filename\s*=\s*(?:"([^"]+)"|([^;]+))/i.exec(header);
  function decode(value: string) {
    try { return decodeURIComponent(value); } catch { return value; }
  }
  const url = new URL(asset.url);
  const filename = decode(url.pathname.split("/").pop() ?? "");
  const name = (encoded && decode(encoded[1].trim())) || plain?.[1] || plain?.[2] ||
    (/\.pdf$/i.test(filename) ? filename : tabTitle?.trim() || filename);
  const title = name?.split(/[\\/]/).pop()?.replace(/[\p{Cc}\s]+/gu, " ").trim();
  return [...(title || url.hostname)].slice(0, 1024).join("");
}

async function webPdf(tabId: number, url: string, title?: string) {
  const source = new URL(url);
  let asset: Asset;
  try {
    asset = await fetchAsset(url, maxTotalBytes, 30_000, undefined, "PDF");
  } catch (error) {
    if (error instanceof TypeError && !(await browser.permissions.contains(pdfAccess(source)))) {
      retryPdf.set(tabId, url);
      throw new Error(`Click the clipper again to allow PDF downloads from ${source.hostname}.`);
    }
    throw error;
  }
  return { clip: { url, title: pdfTitle(asset, title) }, pdf: base64(asset.bytes) };
}

async function setStatus(tabId: number, text: string, title: string, color: string) {
  // The tab can close while the host writes the clip.
  await Promise.allSettled([
    browser.action.setBadgeBackgroundColor({ tabId, color }),
    browser.action.setBadgeText({ tabId, text }),
    browser.action.setTitle({ tabId, title }),
  ]);
}

browser.action.onClicked.addListener(async (tab) => {
  const tabId = tab.id;
  if (tabId === undefined || active.has(tabId)) return;
  active.add(tabId);
  try {
    // Only the toolbar click's own tab URL can authorize a local import.
    // Never interpret a page link or a viewer's query parameter as a file.
    const local = tab.url?.startsWith("file:") ? new URL(tab.url) : undefined;
    const retry = retryPdf.get(tabId);
    retryPdf.delete(tabId);
    if (retry && retry === pdfSource(tab.url)) {
      const granted = await browser.permissions.request(pdfAccess(new URL(retry)));
      if (!granted) throw new Error("Firefox needs access to this site to download its PDF.");
    }
    await setStatus(tabId, "…", "Saving to Commonplace…", "#2D3C58");
    let payload;
    let warning = "";
    if (local) {
      if (local.host || !/\.pdf$/i.test(local.pathname)) {
        throw new Error("Open a local PDF in Firefox to clip it.");
      }
      payload = { type: "import-local-pdf", url: local.href };
    } else {
      const capture = await readTab(tab, tabId);
      if ("pdf" in capture) {
        payload = { type: "import-web-clip", ...await webPdf(tabId, capture.url, tab.title) };
      } else {
        const { body, images, missed, needsAccess } = await collect(tabId, capture);
        if (capture.transcriptMissing) {
          warning = "Saved the YouTube video to Commonplace without a transcript.";
        } else if (missed) {
          const hint = needsAccess ? " Check the clipper’s image download settings for other sites." : "";
          warning = `Saved to Commonplace with ${missed} unavailable ${missed === 1 ? "image" : "images"}.${hint}`;
        }
        payload = {
          type: "import-web-clip",
          clip: {
            url: capture.url, title: capture.title, authors: capture.authors,
            "published-on": capture.publishedOn, body,
          },
          images,
        };
      }
    }
    const request = { "capture-id": crypto.randomUUID(), ...payload };
    // A disconnected reply may follow a successful write. Keep the capture
    // identifier stable so the host can return the original saved note.
    const send = () => browser.runtime.sendNativeMessage(COMMONPLACE_NATIVE_HOST, request);
    const reply = await send().catch(() => send());
    if (!reply?.ok) throw new Error(reply?.error || "Check the Commonplace native host.");
    if (warning) {
      await setStatus(tabId, "!", warning, "#915028");
    } else {
      await setStatus(tabId, "✓", "Saved to Commonplace.", "#257343");
    }
  } catch (error) {
    if (retryPdf.has(tabId)) {
      await setStatus(tabId, "?", String(error), "#915028");
    } else {
      await setStatus(tabId, "×", `Couldn't save to Commonplace. ${error}`, "#AD3030");
    }
  } finally {
    active.delete(tabId);
  }
});
