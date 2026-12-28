export function youtubeVideoId(url: URL): string | undefined {
  const { hostname, pathname, searchParams } = url;
  if (hostname === "youtu.be") return /^\/([\w-]+)\/?$/.exec(pathname)?.[1];
  if (hostname !== "youtube.com" && !hostname.endsWith(".youtube.com")) return;
  if (pathname === "/watch") {
    const id = searchParams.get("v");
    return id && /^[\w-]+$/.test(id) ? id : undefined;
  }
  return /^\/shorts\/([\w-]+)\/?$/.exec(pathname)?.[1];
}

// Handle Defuddle's grouped transcript and the rendered YouTube panel alike.
function linkTimestamps(content: DocumentFragment, videoId: string): boolean {
  let linked = false;
  const watch = new URL("https://www.youtube.com/watch");
  watch.searchParams.set("v", videoId);
  for (const timestamp of content.querySelectorAll(
    ".youtube.transcript .transcript-segment > strong",
  )) {
    const time = timestamp.textContent?.trim();
    if (!time || !/^\d+(?::[0-5]\d){1,2}$/.test(time)) continue;
    const seconds = time.split(":").reduce((total, part) => total * 60 + Number(part), 0);
    if (!Number.isSafeInteger(seconds)) continue;
    watch.searchParams.set("t", String(seconds));
    const link = document.createElement("a");
    link.href = watch.href;
    timestamp.replaceWith(link);
    link.textContent = time;
    linked = true;
  }
  return linked;
}

const expandedPanel =
  'ytd-engagement-panel-section-list-renderer[visibility="ENGAGEMENT_PANEL_VISIBILITY_EXPANDED"]';
const openTranscriptPanel =
  `${expandedPanel}[target-id="engagement-panel-searchable-transcript"], ` +
  `${expandedPanel} [data-target-id="PAmodern_transcript_view"]`;

function readTranscriptPanel(): HTMLElement | undefined {
  const transcript = document.createElement("section");
  // Use the same transcript markup as Defuddle so both paths share the link conversion.
  transcript.className = "youtube transcript";
  const rows = document.querySelectorAll(
    "transcript-segment-view-model, ytd-transcript-segment-renderer",
  );
  for (const row of rows) {
    if (!row.closest(expandedPanel)) continue;
    const time = row
      .querySelector(".segment-timestamp, .ytwTranscriptSegmentViewModelTimestamp")
      ?.textContent?.trim();
    const text = row
      .querySelector(".segment-text, .ytAttributedStringHost, .yt-core-attributed-string")
      ?.textContent?.trim();
    if (!time || !text) continue;
    const line = document.createElement("p");
    line.className = "transcript-segment";
    const timestamp = document.createElement("strong");
    timestamp.textContent = time;
    line.append(timestamp, ` · ${text}`);
    transcript.append(line);
  }
  if (!transcript.childElementCount) return;
  const heading = document.createElement("h2");
  heading.textContent = "Transcript";
  transcript.prepend(heading);
  return transcript;
}

async function waitFor<T>(find: () => T | null | undefined): Promise<T | undefined> {
  for (let attempt = 0; attempt < 30; attempt++) {
    const found = find();
    if (found) return found;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

async function openTranscript(): Promise<HTMLElement | undefined> {
  const loaded = readTranscriptPanel();
  if (loaded) return loaded;
  if (document.querySelector(openTranscriptPanel)) return waitFor(readTranscriptPanel);

  // Some desktop layouts load the transcript button only after expanding the description.
  const findButton = () =>
    document.querySelector<HTMLButtonElement>(
      "ytd-video-description-transcript-section-renderer button",
    );
  let button = findButton();
  if (!button) {
    const expand = document.querySelector<HTMLElement>("#description-inline-expander #expand");
    if (!expand) return;
    expand.click();
    button = (await waitFor(findButton)) ?? null;
  }
  if (!button) return;
  button.click();
  return waitFor(readTranscriptPanel);
}

export async function addTranscript(content: DocumentFragment, videoId: string): Promise<boolean> {
  if (linkTimestamps(content, videoId)) return true;
  const panel = await openTranscript();
  if (!panel) return false;
  content.append(panel);
  return linkTimestamps(content, videoId);
}
