import {
  ALL_FORMATS,
  type InputVideoTrack,
  type InputAudioTrack,
  Input,
  FilePathSource,
  FilePathTarget,
  Output,
  Mp4OutputFormat,
  WebMOutputFormat,
  EncodedPacketSink,
  EncodedAudioPacketSource,
  EncodedVideoPacketSource,
} from "mediabunny";

const openMedia = (path: string) =>
  new Input({ formats: ALL_FORMATS, source: new FilePathSource(path) });
export async function mergeTracks(
  videoPath: string,
  audioPath: string,
  target: string,
) {
  const vi = openMedia(videoPath),
    ai = openMedia(audioPath);
  try {
    const video = await vi.getPrimaryVideoTrack(),
      audio = await ai.getPrimaryAudioTrack();
    if (!video || !audio)
      throw new Error("One of the downloaded tracks is missing.");
    await muxTracks(video, audio, target);
  } finally {
    vi.dispose();
    ai.dispose();
  }
}

export async function muxTracks(
  video: InputVideoTrack,
  audio: InputAudioTrack,
  target: string,
  progress?: (bytes: number) => void,
) {
  const output = new Output({
    format: target.endsWith(".webm")
      ? new WebMOutputFormat()
      : new Mp4OutputFormat(),
    target: new FilePathTarget(target),
  });
  try {
    const vc = await video.getCodec(),
      ac = await audio.getCodec();
    if (!vc || !ac) throw new Error("The downloaded codec is unsupported.");
    const vs = new EncodedVideoPacketSource(vc),
      as = new EncodedAudioPacketSource(ac);
    output.addVideoTrack(vs, { rotation: await video.getRotation() });
    output.addAudioTrack(as);
    await output.start();
    const copyVideo = async () => {
      const decoderConfig = await video.getDecoderConfig();
      let first = true;
      for await (const packet of new EncodedPacketSink(video).packets()) {
        await vs.add(
          packet,
          first && decoderConfig ? { decoderConfig } : undefined,
        );
        progress?.(packet.data.byteLength);
        first = false;
      }
      vs.close();
    };
    const copyAudio = async () => {
      const decoderConfig = await audio.getDecoderConfig();
      let first = true;
      for await (const packet of new EncodedPacketSink(audio).packets()) {
        await as.add(
          packet,
          first && decoderConfig ? { decoderConfig } : undefined,
        );
        progress?.(packet.data.byteLength);
        first = false;
      }
      as.close();
    };
    await Promise.all([copyVideo(), copyAudio()]);
    await output.finalize();
  } catch (error) {
    await output.cancel().catch(() => {});
    throw error;
  }
}

export async function validateMedia(path: string, expectedSeconds?: number) {
  const input = openMedia(path);
  try {
    const video = await input.getPrimaryVideoTrack(),
      audio = await input.getPrimaryAudioTrack();
    if (!video || !audio)
      throw new Error("Output is missing the audio or video track.");
    for (const track of [video, audio]) {
      const sink = new EncodedPacketSink(track);
      const first = await sink.getFirstPacket(),
        last = await sink.getPacket(Infinity);
      if (!first?.data.length || !last?.data.length)
        throw new Error("Output contains an empty track.");
      const duration = last.timestamp + last.duration - first.timestamp;
      if (
        expectedSeconds &&
        Math.abs(duration - expectedSeconds) >
          Math.max(2, expectedSeconds * 0.01)
      ) {
        throw new Error(
          "The downloaded track duration does not match the source.",
        );
      }
    }
  } finally {
    input.dispose();
  }
}
