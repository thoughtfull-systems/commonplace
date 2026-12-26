import { fetchAsset } from "./assets";
import type { Capture, ImageReference } from "./content";

declare const COMMONPLACE_NATIVE_HOST: string;

const active = new Set<number>();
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
      Promise<Uint8Array<ArrayBuffer>>
    >({
      args: [url, maxBytes, timeout, origin],
      func: fetchAsset,
      target: { tabId },
    });
    if (!injected?.result) throw new Error("Image unavailable.");
    bytes = await injected.result;
  } else {
    bytes = await fetchAsset(url, maxBytes, timeout);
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

async function setStatus(tabId: number, text: string, title: string, color: string) {
  // The tab can close while the host writes the article.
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
    await setStatus(tabId, "…", "Saving to Commonplace…", "#2D3C58");
    const [injected] = await browser.scripting.executeScript<[], Capture>({
      files: ["content.js"], target: { tabId },
    });
    if (!injected?.result) throw new Error(injected?.error?.message ?? "Open an article to clip it.");
    const capture = injected.result;
    const { images, body, missed, needsAccess } = await collect(tabId, capture);
    const request = {
      type: "import-web-clip",
      "capture-id": crypto.randomUUID(),
      clip: {
        url: capture.url, title: capture.title, authors: capture.authors,
        "published-on": capture.publishedOn, body,
      },
      images,
    };
    // A disconnected reply may follow a successful write. Keep the capture
    // identifier stable so the host can return the original saved note.
    const send = () => browser.runtime.sendNativeMessage(COMMONPLACE_NATIVE_HOST, request);
    const reply = await send().catch(() => send());
    if (!reply?.ok) throw new Error(reply?.error || "Check the Commonplace native host.");
    if (missed) {
      const hint = needsAccess ? " Check the clipper’s image download settings for other sites." : "";
      await setStatus(tabId, "!", `Saved to Commonplace with ${missed} unavailable ${missed === 1 ? "image" : "images"}.${hint}`, "#915028");
    } else {
      await setStatus(tabId, "✓", "Saved to Commonplace.", "#257343");
    }
  } catch (error) {
    await setStatus(tabId, "×", `Couldn't save to Commonplace. ${error}`, "#AD3030");
  } finally {
    active.delete(tabId);
  }
});
