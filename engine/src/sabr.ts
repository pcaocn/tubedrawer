import type { SabrStream } from "googlevideo/sabr-stream";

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
