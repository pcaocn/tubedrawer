import type { SabrStream } from "googlevideo/sabr-stream";

// YouTube.js processes the player URL, then inserts its release-time WEB
// version. Use the version from the player session that issued this URL.
export function webStreamSession(
  offered: string,
  resolved: string,
  sessionVersion: string,
) {
  const source = new URL(offered);
  const endpoint = new URL(resolved);
  const offeredVersion = source.searchParams.get("cver");
  const version = offeredVersion ?? sessionVersion;
  const signed = ["sparams", "lsparams"].some((key) =>
    source.searchParams.get(key)?.split(",").includes("cver"),
  );
  if (signed && offeredVersion === null) {
    endpoint.searchParams.delete("cver");
  } else {
    endpoint.searchParams.set("cver", version);
  }
  return { endpoint: endpoint.href, version };
}

export class VerificationRejected extends Error {
  constructor() {
    super("YouTube declined verification for this download.");
  }
}

export function startSabrDownload(
  stream: SabrStream,
  options: Parameters<SabrStream["start"]>[0],
) {
  let rejection: VerificationRejected | undefined;
  let aborting: ReturnType<SabrStream["abort"]> | undefined;
  const abort = () => (aborting ??= stream.abort());
  // A pending status can resolve normally. A rejection cannot change by
  // repeating the request with the same verification context.
  stream.on("streamProtectionStatusUpdate", ({ status }) => {
    if (status === 3 && !rejection) {
      rejection = new VerificationRejected();
      void abort();
    }
  });
  const opened = stream.start(options);
  return {
    video: opened.videoStream,
    audio: opened.audioStream,
    async stop() {
      await abort();
      // Both readers surface a generic abort. Preserve the server's reason.
      if (rejection) throw rejection;
    },
  };
}
