// Firefox also injects this function into the isolated tab context for images
// that require the reader's existing same-origin session. Keep it self-contained.
export async function fetchAsset(
  url: string,
  maxBytes: number,
  timeout: number,
  origin?: string,
): Promise<Uint8Array<ArrayBuffer>> {
  const source = new URL(url);
  if (origin && (location.origin !== origin || source.origin !== origin)) {
    throw new Error("The page changed during capture.");
  }
  if (!["http:", "https:", "data:", "blob:"].includes(source.protocol) || source.username || source.password) {
    throw new Error("Unsupported image address.");
  }
  const response = await fetch(url, {
    credentials: origin ? "same-origin" : "omit",
    // Publishers often serve pictures through a redirect to their image CDN.
    // Same-origin credentials are dropped if that redirect leaves the site.
    redirect: "follow",
    referrerPolicy: origin ? "same-origin" : "no-referrer",
    signal: AbortSignal.timeout(timeout),
  });
  if (!response.ok || !response.body) throw new Error("Image unavailable.");
  const reader = response.body.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      total += value.length;
      if (total > maxBytes) throw new Error("Image too large.");
      chunks.push(value);
    }
  } finally {
    await reader.cancel();
  }
  const bytes = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, offset);
    offset += chunk.length;
  }
  return bytes;
}
