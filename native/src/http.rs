use anyhow::{Context, Result, ensure};
use reqwest::{
    blocking::{Client, Response},
    header,
    redirect::Policy,
};
use std::{
    io::{Read, Write},
    time::Duration,
};
use url::Url;

pub fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|h| {
            ["youtube.com", "googlevideo.com"]
                .iter()
                .any(|s| h == *s || h.ends_with(&format!(".{s}")))
        })
}

pub struct Http(Client);

impl Http {
    pub fn new() -> Result<Self> {
        let redirects = Policy::custom(|attempt| {
            let url = attempt.url();
            if url.host_str() == Some("www.google.com") && url.path().starts_with("/sorry/") {
                return attempt.stop();
            }
            if allowed(url) && attempt.previous().len() < 6 {
                attempt.follow()
            } else {
                attempt.error("Unexpected media redirect")
            }
        });
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .redirect(redirects)
            .user_agent("TubeDrawer/0.1")
            .build()?;
        Ok(Self(client))
    }
    #[cfg(test)]
    pub fn local() -> Result<Self> {
        Ok(Self(
            Client::builder()
                .no_proxy()
                .redirect(Policy::none())
                .build()?,
        ))
    }
    pub fn sabr(&self, url: &Url, body: Vec<u8>) -> Result<Response> {
        let permitted = allowed(url);
        #[cfg(test)]
        let permitted =
            permitted || (url.scheme() == "http" && url.host_str() == Some("127.0.0.1"));
        ensure!(permitted, "Unexpected SABR media host");
        let response = self
            .0
            .post(url.clone())
            .header(header::CONTENT_TYPE, "application/x-protobuf")
            .header(header::ACCEPT, "application/vnd.yt-ump")
            .header(header::ACCEPT_ENCODING, "identity")
            .timeout(Duration::from_secs(150))
            .body(body)
            .send()
            .map_err(|e| e.without_url())?;
        let status = response.status().as_u16();
        if matches!(status, 401 | 403) {
            anyhow::bail!(VerificationRequired(
                "YouTube declined access to the SABR stream."
            ))
        }
        ensure!(status == 200, "SABR media request returned HTTP {status}");
        let mime = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("");
        ensure!(
            mime.eq_ignore_ascii_case("application/vnd.yt-ump"),
            "YouTube returned an unexpected SABR content type"
        );
        Ok(response)
    }
    fn get(&self, url: &Url, range: Option<(u64, u64)>, timeout: Duration) -> Result<Response> {
        let permitted = allowed(url);
        #[cfg(test)]
        let permitted =
            permitted || (url.scheme() == "http" && url.host_str() == Some("127.0.0.1"));
        ensure!(permitted, "Unexpected YouTube media host");
        let mut req = self
            .0
            .get(url.clone())
            .timeout(timeout)
            .header(header::ACCEPT_ENCODING, "identity");
        if let Some((start, end)) = range {
            req = req.header(header::RANGE, format!("bytes={start}-{end}"));
        }
        let response = req.send().map_err(|e| e.without_url())?;
        let status = response.status().as_u16();
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(header::LOCATION)
                .and_then(|h| h.to_str().ok())
                .and_then(|s| Url::parse(s).ok());
            if location.is_some_and(|u| {
                u.host_str() == Some("www.google.com") && u.path().starts_with("/sorry/")
            }) {
                anyhow::bail!(VerificationRequired(
                    "Google requested verification before returning the YouTube watch page."
                ));
            }
        }
        ensure!(
            status != 401 && status != 403,
            "YouTube declined this media request (HTTP {status})"
        );
        if let Some((start, end)) = range {
            let value = response
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|h| h.to_str().ok());
            ensure!(
                status == 206
                    && value
                        .and_then(|v| v.split_once('/'))
                        .is_some_and(|(v, _)| v == format!("bytes {start}-{end}")),
                "Media server returned an incorrect byte range"
            );
        } else {
            ensure!(status == 200, "YouTube returned HTTP {status}");
        }
        Ok(response)
    }
    pub fn document(&self, url: &Url) -> Result<(Url, Vec<u8>)> {
        let r = self.get(url, None, Duration::from_secs(45))?;
        let final_url = r.url().clone();
        let mut data = Vec::new();
        const LIMIT: u64 = 16 * 1024 * 1024;
        r.take(LIMIT + 1)
            .read_to_end(&mut data)
            .context("Reading YouTube metadata")?;
        ensure!(data.len() as u64 <= LIMIT, "YouTube metadata is too large");
        Ok((final_url, data))
    }
    pub fn copy(
        &self,
        url: &Url,
        range: Option<(u64, u64)>,
        out: &mut impl Write,
        progress: &mut impl FnMut(u64),
    ) -> Result<()> {
        let mut response = self.get(url, range, Duration::from_secs(60 * 60 * 4))?;
        let expected = range.map(|(a, b)| b - a + 1).or(response.content_length());
        let mut buf = [0u8; 65536];
        let mut size = 0;
        loop {
            let n = response.read(&mut buf).context("Reading media bytes")?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            size += n as u64;
            progress(n as u64);
        }
        ensure!(
            size > 0 && expected.is_none_or(|n| n == size),
            "Media transfer was incomplete"
        );
        Ok(())
    }
}

#[derive(Debug)]
pub struct VerificationRequired(pub &'static str);
impl std::fmt::Display for VerificationRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for VerificationRequired {}
