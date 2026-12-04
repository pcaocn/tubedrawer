export type Quality = "best" | "1080" | "720";
export type Appearance = "system" | "light" | "dark";
export interface Settings {
  folder: string;
  limit: number;
  appearance: Appearance;
}
export interface Job {
  id: string;
  video: string;
  title: string;
  author: string;
  quality: Quality;
  stage: string;
  error: string | null;
  error_code: string | null;
  file: string | null;
  resolution: number;
  extension: string;
  bytes: number;
  total: number;
  created: number;
  finished: number | null;
}
export interface Snapshot {
  jobs: Job[];
  settings: Settings;
}
export interface Playlist {
  title: string;
  entries: {
    id: string;
    title: string;
    duration: string;
    available: boolean;
  }[];
}
export const qualities: Record<Quality, string> = {
  best: "Highest available",
  "1080": "Up to 1080p",
  "720": "Up to 720p",
};
export function verificationRejected(
  job: Pick<Job, "stage" | "error_code" | "error">,
) {
  return (
    job.stage === "Failed" &&
    (job.error_code === "verification_rejected" ||
      /^Stream protection attestation rejected after [0-9]+ attempts$/.test(
        job.error ?? "",
      ))
  );
}
export function byteSize(bytes: number) {
  return bytes >= 1e9
    ? (bytes / 1e9).toFixed(2) + " GB"
    : bytes >= 1e6
      ? (bytes / 1e6).toFixed(1) + " MB"
      : Math.ceil(bytes / 1e3) + " KB";
}
