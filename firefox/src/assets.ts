export interface Asset {
  bytes: Uint8Array<ArrayBuffer>;
  disposition: string | null;
  url: string;
}

// Firefox also injects this function into the isolated tab context for images
// that require the reader's existing same-origin session. Keep it self-contained.
export async function fetchAsset(
  url: string,
  maxBytes: number,
  timeout: number,
  origin?: string,
  kind: "Image" | "PDF" = "Image",
): Promise<Asset> {
  const source = new URL(url);
  const pdf = kind === "PDF";
  if (origin && (location.origin !== origin || source.origin !== origin)) {
    throw new Error("The page changed during capture.");
  }
  if (!["http:", "https:", "data:", "blob:"].includes(source.protocol) || source.username || source.password) {
    throw new Error(`Unsupported ${kind} address.`);
  }
  const response = await fetch(url, {
    credentials: origin ? "same-origin" : "omit",
    headers: pdf ? { Accept: "application/pdf" } : undefined,
    // Publishers often serve pictures through a redirect to their image CDN.
    // Same-origin credentials are dropped if that redirect leaves the site.
    redirect: "follow",
    referrerPolicy: origin ? "same-origin" : "no-referrer",
    signal: AbortSignal.timeout(timeout),
  });
  if (!response.ok || !response.body || response.status === 206) {
    throw new Error(`${kind} unavailable (HTTP ${response.status}).`);
  }
  const reader = response.body.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  let header = "";
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      total += value.length;
      if (total > maxBytes) throw new Error(pdf ? "Web PDF exceeds 32 MiB." : "Image too large.");
      if (pdf && header.length < 5) {
        header += String.fromCharCode(...value.subarray(0, 5 - header.length));
        if (!"%PDF-".startsWith(header)) throw new Error("The site did not return a PDF. Open the PDF itself to clip it.");
      }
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
  return { bytes, disposition: response.headers.get("Content-Disposition"), url: response.url };
}
