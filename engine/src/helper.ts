import { playlist } from "./playlist.ts";

try {
  const [id] = process.argv.slice(2);
  if (!id || !/^[\w-]{2,128}$/.test(id)) throw new Error("Invalid playlist ID.");
  console.log(JSON.stringify({ kind: "playlist", ...(await playlist(id)) }));
} catch (error) {
  const message = String((error as Error).message).replace(/https?:\/\/\S+/g, "[URL]").slice(0,350);
  console.log(JSON.stringify({ kind: "error", message }));
  process.exitCode = 1;
}
