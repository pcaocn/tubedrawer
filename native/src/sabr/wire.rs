// Field numbers from the googlevideo video_streaming protobuf definitions.
// Only fields used for finite, on-demand playback are decoded here.
use prost::Message;

#[derive(Clone, PartialEq, Eq, Message)]
pub struct Format {
    #[prost(uint32, tag = "1")]
    pub itag: u32,
    #[prost(uint64, optional, tag = "2")]
    pub modified: Option<u64>,
    #[prost(string, optional, tag = "3")]
    pub tags: Option<String>,
}
#[derive(Clone, PartialEq, Message)]
pub struct Request {
    #[prost(message, required, tag = "1")]
    pub state: AbrState,
    #[prost(message, repeated, tag = "2")]
    pub initialized: Vec<Format>,
    #[prost(message, repeated, tag = "3")]
    pub buffered: Vec<Buffered>,
    #[prost(bytes, required, tag = "5")]
    pub config: Vec<u8>,
    #[prost(message, required, tag = "16")]
    pub audio: Format,
    #[prost(message, required, tag = "17")]
    pub video: Format,
    #[prost(message, required, tag = "19")]
    pub context: Streamer,
}
#[derive(Clone, PartialEq, Message)]
pub struct AbrState {
    #[prost(uint32, tag = "21")]
    pub resolution: u32,
    #[prost(int64, required, tag = "28")]
    pub time: i64,
    #[prost(uint32, required, tag = "40")]
    pub tracks: u32,
}
#[derive(Clone, PartialEq, Message)]
pub struct Buffered {
    #[prost(message, required, tag = "1")]
    pub format: Format,
    #[prost(uint64, tag = "2")]
    pub start: u64,
    #[prost(uint64, tag = "3")]
    pub duration: u64,
    #[prost(uint32, required, tag = "4")]
    pub first: u32,
    #[prost(uint32, required, tag = "5")]
    pub last: u32,
}
#[derive(Clone, PartialEq, Message)]
pub struct Streamer {
    #[prost(message, optional, tag = "1")]
    pub client: Option<Client>,
    #[prost(bytes, optional, tag = "3")]
    pub cookie: Option<Vec<u8>>,
}
#[derive(Clone, PartialEq, Message)]
pub struct Client {
    #[prost(uint32, tag = "16")]
    pub name: u32,
    #[prost(string, tag = "17")]
    pub version: String,
}
#[derive(Clone, PartialEq, Message)]
pub struct Init {
    #[prost(string, tag = "1")]
    pub video: String,
    #[prost(message, optional, tag = "2")]
    pub format: Option<Format>,
    #[prost(uint32, optional, tag = "4")]
    pub final_seq: Option<u32>,
}
#[derive(Clone, PartialEq, Message)]
pub struct Header {
    #[prost(uint32, optional, tag = "1")]
    pub id: Option<u32>,
    #[prost(string, tag = "2")]
    pub video: String,
    #[prost(uint32, tag = "3")]
    pub itag: u32,
    #[prost(uint64, optional, tag = "4")]
    pub modified: Option<u64>,
    #[prost(string, optional, tag = "5")]
    pub tags: Option<String>,
    #[prost(uint32, tag = "7")]
    pub compression: u32,
    #[prost(bool, tag = "8")]
    pub init: bool,
    #[prost(uint32, optional, tag = "9")]
    pub seq: Option<u32>,
    #[prost(uint64, optional, tag = "11")]
    pub start: Option<u64>,
    #[prost(uint64, optional, tag = "12")]
    pub duration: Option<u64>,
    #[prost(message, optional, tag = "13")]
    pub format: Option<Format>,
    #[prost(uint64, optional, tag = "14")]
    pub length: Option<u64>,
    #[prost(message, optional, tag = "15")]
    pub range: Option<TimeRange>,
    #[prost(uint64, tag = "17")]
    pub offset: u64,
}
#[derive(Clone, PartialEq, Message)]
pub struct TimeRange {
    #[prost(uint64, tag = "1")]
    pub start: u64,
    #[prost(uint64, tag = "2")]
    pub duration: u64,
    #[prost(uint32, tag = "3")]
    pub scale: u32,
}
#[derive(Clone, PartialEq, Message)]
pub struct Policy {
    #[prost(uint32, tag = "4")]
    pub backoff: u32,
    #[prost(bytes, optional, tag = "7")]
    pub cookie: Option<Vec<u8>>,
}
#[derive(Clone, PartialEq, Message)]
pub struct Protection {
    #[prost(int32, tag = "1")]
    pub status: i32,
    #[prost(uint32, optional, tag = "2")]
    pub max_retries: Option<u32>,
}
#[derive(Clone, PartialEq, Message)]
pub struct Redirect {
    #[prost(string, tag = "1")]
    pub url: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct PlaybackError {
    #[prost(string, tag = "1")]
    pub kind: String,
    #[prost(int32, optional, tag = "2")]
    pub code: Option<i32>,
}
