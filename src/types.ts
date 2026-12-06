export type DownloadFormat = "mp4" | "mp3";
export type Appearance = "system" | "light" | "dark";
export interface Settings {
  folder: string;
  limit: number;
  appearance: Appearance;
  terminal_enabled: boolean;
}
export interface Job {
  id: string;
  video: string;
  title: string;
  author: string;
  stage: string;
  error: string | null;
  error_code: string | null;
  file: string | null;
  resolution: number;
  extension: string;
  format: DownloadFormat;
  bytes: number;
  total: number;
  track: string;
  progress_text: string;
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
export function jobError(job: Pick<Job, "stage" | "error" | "error_code">) {
  if (job.error) return job.error;
  if (job.stage === "Failed" && job.error_code === "verification_rejected")
    return "YouTube requested verification.";
  return null;
}
export function byteSize(bytes: number) {
  return bytes >= 1e9
    ? (bytes / 1e9).toFixed(2) + " GB"
    : bytes >= 1e6
      ? (bytes / 1e6).toFixed(1) + " MB"
      : Math.ceil(bytes / 1e3) + " KB";
}
