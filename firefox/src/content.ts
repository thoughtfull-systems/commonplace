import Defuddle, { createMarkdownContent } from "defuddle/full";
import { addTranscript, youtubeVideoId } from "./youtube";

export interface ImageReference {
  alt: string;
  url: string;
  fallbackUrl?: string;
}

export interface Capture {
  authors: string[];
  parts: (string | ImageReference)[];
  publishedOn?: string;
  title: string;
  transcriptMissing?: boolean;
  url: string;
}

function httpUrl(value: string, base: string): string | undefined {
  try {
    const url = new URL(value, base);
    if (["http:", "https:"].includes(url.protocol) && !url.username && !url.password) {
      return url.href;
    }
  } catch {
    // The page supplied a malformed link.
  }
}

function imageUrl(value: string, base: string): string | undefined {
  if (!value.trim()) return;
  if (/^data:image\//i.test(value) && value.length <= 8 * 1024 * 1024) return value;
  try {
    const url = new URL(value, base);
    if (url.protocol === "blob:" && url.origin === location.origin) return url.href;
  } catch {
    return;
  }
  return httpUrl(value, base);
}

function authorsFromPage(fallback: string): string[] {
  const encoder = new TextEncoder();
  function names(values: string[]) {
    return [...new Set(values.map((text) => text.trim().replace(/\s+/g, " ").replace(/^by\s+/i, "")))]
      .filter((name) => name && !/^https?:/i.test(name) && encoder.encode(name).length <= 1024)
      .slice(0, 64);
  }
  function meta(selector: string) {
    return Array.from(document.querySelectorAll<HTMLMetaElement>(selector), (tag) => tag.content);
  }

  // Only use the current story's byline. Sidebars and related posts often have
  // their own rel=author links, and the CMS account may be the page's publisher.
  const heading = document.querySelector("article h1, main h1, .elementor-location-single h1, h1");
  const article = heading?.closest("article, .elementor-location-single, main, [role='main']");
  const byline = article?.querySelectorAll<HTMLElement>(
    '[itemprop="author"], [rel~="author"], .byline .author, .elementor-post-info__item--type-author',
  );
  const visible: string[] = [];
  for (const author of byline ?? []) {
    if (author.closest("aside, nav, footer, .related, .comments") ||
        author.closest("article, .elementor-location-single, main, [role='main']") !== article ||
        !author.getClientRects().length) continue;
    const name = author.querySelector<HTMLElement>('[itemprop="name"], [rel~="author"], .elementor-post-info__item--type-author') ?? author;
    visible.push(name.innerText);
  }
  const writers = names(visible);
  if (writers.length) return writers;

  const credits: string[] = [];
  for (const slot of [1, 2]) {
    const label = meta(`meta[name="twitter:label${slot}"]`)[0];
    if (/^(written by|author|by)$/i.test(label?.trim() ?? "")) {
      credits.push(...meta(`meta[name="twitter:data${slot}"]`));
    }
  }
  return [
    names(meta('meta[name="citation_author"]')),
    names(credits),
    names(meta('meta[name="author"], meta[property="article:author"]')),
    names([fallback]),
  ].find((list) => list.length) ?? [];
}

function calendarDate(value: string): string | undefined {
  const match = /^(\d{4}-\d{2}-\d{2})(?:$|T)/.exec(value.trim());
  if (!match) return;
  const date = new Date(`${match[1]}T00:00:00Z`);
  if (Number.isFinite(date.valueOf()) && date.toISOString().startsWith(match[1])) return match[1];
}

function sourceOf(image: HTMLImageElement): string {
  const lazy = image.getAttribute("data-src") ?? image.getAttribute("data-original");
  const responsive = image.getAttribute("data-srcset") ?? image.getAttribute("srcset");
  return lazy || image.getAttribute("src") || responsive?.split(/[ ,]/, 1)[0] || "";
}

// Some galleries leave a bare filename on a broken picture. Only infer its
// directory when two other photos in the extracted story agree on one.
function pictureFallbacks(images: ImageReference[]) {
  const article = new Set(images.map((image) => image.url));
  const pageDirectory = new URL(".", location.href).href;
  const loaded = new Set<string>();
  const missing = new Map<string, string>();
  for (const image of document.images) {
    if (!image.currentSrc || !article.has(image.currentSrc)) continue;
    const url = new URL(image.currentSrc);
    if (url.origin !== location.origin || !/^https?:$/.test(url.protocol)) continue;
    if (image.naturalWidth) {
      loaded.add(url.href);
    } else if (new URL(".", url).href === pageDirectory && !url.search && !url.hash) {
      const filename = url.pathname.slice(url.pathname.lastIndexOf("/") + 1);
      const src = image.getAttribute("src");
      if (src && !src.includes("/") && /^[\w-]+\.(?:jpe?g|png|gif|webp|avif)$/i.test(filename)) {
        missing.set(url.href, filename);
      }
    }
  }
  if (!missing.size || loaded.size < 2) return;
  const directories = new Set([...loaded].map((url) => new URL(".", url).href));
  if (directories.size !== 1 || directories.has(pageDirectory)) return;
  const [directory] = directories;
  for (const image of images) {
    const filename = missing.get(image.url);
    if (filename) image.fallbackUrl = new URL(filename, directory).href;
  }
}

export type TabContent = Capture | { pdf: true; url: string };

export async function capture(address = location.href): Promise<TabContent> {
  const start = location.href;
  const url = httpUrl(address, start);
  if (!url) throw new Error("Open an HTTP or HTTPS page to clip it.");
  if (document.contentType === "application/pdf") return { pdf: true, url };
  const base = document.baseURI;
  const tabTitle = document.title.trim();
  const currentSources = new Map<string, string>();
  for (const image of document.images) {
    if (image.currentSrc && image.complete && image.naturalWidth) {
      const source = imageUrl(sourceOf(image), base);
      const src = imageUrl(image.getAttribute("src") ?? "", base);
      if (source && (source === src || source === image.currentSrc || image.srcset)) {
        currentSources.set(source, image.currentSrc);
      }
    }
  }

  if (document.contentType !== "text/html" && document.contentType !== "application/xhtml+xml") {
    throw new Error("Open an article in Firefox to clip it.");
  }
  const videoId = youtubeVideoId(new URL(url));
  const reader = new Defuddle(document, { url, includeReplies: false });
  // Only videos need network extraction. Keep the page metadata and panel
  // fallback available if the asynchronous caption request fails.
  const article = videoId ? await reader.parseAsync().catch(() => reader.parse()) : reader.parse();
  const fragment = document.createElement("template");
  fragment.innerHTML = article.content;
  let transcriptMissing = false;
  if (videoId) {
    transcriptMissing = !(await addTranscript(fragment.content, videoId));
    // YouTube switches videos without necessarily replacing this document.
    if (location.href !== start && youtubeVideoId(new URL(location.href)) !== videoId) {
      throw new Error("The video changed. Click again to clip the current video.");
    }
  }
  for (const node of fragment.content.querySelectorAll("script, style, iframe, object, embed")) {
    node.remove();
  }
  for (const anchor of fragment.content.querySelectorAll("a[href]")) {
    const href = httpUrl(anchor.getAttribute("href") ?? "", base);
    if (href) anchor.setAttribute("href", href);
    else anchor.removeAttribute("href");
  }

  // Defuddle removes the first uncaptioned picture matching the page's
  // metadata image. Restore it only when it was actually on the page. A
  // social preview card by itself isn't part of the article.
  const cover = article.image && httpUrl(article.image, base);
  if (cover) {
    // Metadata may still use HTTP while the actual page uses HTTPS.
    const key = (url: string) => url.replace(/^https?:/, "").split("?")[0];
    const matches = (image: HTMLImageElement) => {
      const src = httpUrl(sourceOf(image), base);
      return (src && key(src) === key(cover)) || (image.currentSrc && key(image.currentSrc) === key(cover));
    };
    const original = Array.from(document.images).find(matches);
    if (original && !Array.from(fragment.content.querySelectorAll("img")).some(matches)) {
      const photo = document.createElement("img");
      photo.src = original.currentSrc || imageUrl(sourceOf(original), base) || cover;
      photo.alt = original.alt;
      const figure = document.createElement("figure");
      figure.append(photo);
      fragment.content.prepend(figure);
    }
  }

  const random = crypto.getRandomValues(new Uint32Array(4));
  const marker = `CPCLIP${random.join("X")}X`;
  // Defuddle handles ordinary Markdown escapes. Mark prose dollars for Commonplace's math syntax.
  const dollar = `${marker}DOLLAR`;
  const verbatim = "code, pre, math, .katex, .math, .mwe-math-element";
  const text = document.createTreeWalker(fragment.content, NodeFilter.SHOW_TEXT);
  for (let node = text.nextNode(); node instanceof Text; node = text.nextNode()) {
    if (node.data.includes("$") && !node.parentElement?.closest(verbatim)) {
      node.data = node.data.replaceAll("$", () => dollar);
    }
  }

  // Replace image nodes before Markdown conversion so code and ordinary links stay untouched.
  const images: ImageReference[] = [];
  for (const image of fragment.content.querySelectorAll("img")) {
    const source = imageUrl(sourceOf(image), base);
    const actual = source && imageUrl(currentSources.get(source) ?? source, base);
    const alt = [...image.alt.trim().replace(/\s+/g, " ")].slice(0, 1024).join("");
    const token = `${marker}${images.length}END`;
    images.push({ alt, url: actual ?? "" });
    const parent = image.parentElement;
    if (parent?.tagName === "A" && parent.children.length === 1 && !parent.textContent?.trim()) {
      parent.replaceWith(token);
    } else {
      image.replaceWith(token);
    }
  }

  let markdown = createMarkdownContent(fragment.innerHTML, url).replaceAll(dollar, () => "\\$");
  if (videoId && !markdown.trim()) markdown = `[Watch on YouTube](https://www.youtube.com/watch?v=${videoId})`;
  if (transcriptMissing) markdown += "\n\nTranscript unavailable when clipped.";
  if (new TextEncoder().encode(markdown).length > 1024 * 1024) {
    throw new Error("Article text exceeds 1 MiB.");
  }
  const parts: Capture["parts"] = [];
  let offset = 0;
  for (const match of markdown.matchAll(new RegExp(`${marker}(\\d+)END`, "g"))) {
    if (match.index > offset) parts.push(markdown.slice(offset, match.index));
    parts.push(images[Number(match[1])]);
    offset = match.index + match[0].length;
  }
  if (offset < markdown.length) parts.push(markdown.slice(offset));
  if (!markdown.trim()) throw new Error("No article content was found.");
  pictureFallbacks(parts.filter((part) => typeof part !== "string"));
  return {
    authors: authorsFromPage(article.author ?? ""),
    transcriptMissing,
    parts,
    publishedOn: calendarDate(article.published ?? ""),
    title: [...(article.title?.trim() || tabTitle || new URL(url).hostname)]
      .slice(0, 1024)
      .join(""),
    url,
  };
}
