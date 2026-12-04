export type Source = { kind: "video" | "playlist"; id: string };
export function parseLink(value: string): Source {
  const url = new URL(value.trim());
  const host = url.hostname.toLowerCase();
  const short = host === "youtu.be";
  if (
    !["http:", "https:"].includes(url.protocol) ||
    url.username ||
    url.password ||
    url.port ||
    (!short &&
      ![
        "youtube.com",
        "www.youtube.com",
        "m.youtube.com",
        "music.youtube.com",
      ].includes(host))
  ) {
    throw new Error("Paste a YouTube video or playlist link.");
  }
  const list = url.searchParams.get("list");
  if (list && /^[\w-]{2,128}$/.test(list))
    return { kind: "playlist", id: list };
  const id = short
    ? url.pathname.slice(1)
    : url.pathname === "/watch"
      ? url.searchParams.get("v")
      : url.pathname.match(/^\/(?:shorts|embed|live)\/([\w-]{11})\/?$/)?.[1];
  if (!id || !/^[\w-]{11}$/.test(id))
    throw new Error("This link does not identify a YouTube video or playlist.");
  return { kind: "video", id };
}
