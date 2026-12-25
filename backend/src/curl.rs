//! One request through the system's curl, shared by the AI providers and
//! NeonJudge.
use std::{fmt, io, process::Stdio, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// How long the overall deadline outlasts curl's own time limit.
pub(crate) const GRACE_SECONDS: u64 = 5;
/// The line break and three digits curl writes after the body.
const STATUS_BYTES: usize = 4;
/// curl's exit code for a response over `--max-filesize`.
const EXIT_TOO_LARGE: i32 = 63;

/// True only for loopback hosts where local unencrypted HTTP (e.g. oMLX) is allowed.
pub fn is_loopback_url(url: &str) -> bool {
    url::Url::parse(url.trim()).is_ok_and(|url| is_loopback_host(&url))
}

pub(crate) fn is_loopback_host(url: &url::Url) -> bool {
    matches!(
        url.host_str(),
        Some("127.0.0.1" | "localhost" | "[::1]" | "::1")
    )
}

/// A JSON request. Only a loopback endpoint may use plain HTTP.
pub(crate) struct Request<'a> {
    pub(crate) endpoint: &'a str,
    /// Headers besides the content type. They can hold a credential.
    pub(crate) headers: &'a [String],
    /// Sent with POST. A request without a body is a GET.
    pub(crate) body: Option<&'a str>,
    /// Without a limit the request runs until it ends or its future is dropped.
    pub(crate) max_time: Option<Duration>,
    pub(crate) max_bytes: usize,
}

/// Why a request brought no successful response. There is no `Debug` output,
/// because the body of a failed response must not reach a log by accident.
pub(crate) enum Error {
    /// curl could not be run.
    Io(io::Error),
    TimedOut,
    TooLarge,
    Failed(Failed),
}

/// A curl run that failed, or a response without a success status.
pub(crate) struct Failed {
    pub(crate) exit: Option<i32>,
    /// Zero without a response.
    pub(crate) status: u16,
    pub(crate) body: Vec<u8>,
    /// What curl printed about it.
    message: String,
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "curl could not run: {error}"),
            Self::TimedOut => f.write_str("the request timed out"),
            Self::TooLarge => f.write_str("the response is too large"),
            Self::Failed(failed) => f.write_str(failed.message.trim()),
        }
    }
}

/// Send `request` and return the body of a successful response. Dropping the
/// future stops curl.
pub(crate) async fn send(request: Request<'_>) -> Result<Vec<u8>, Error> {
    let Some(limit) = request.max_time else {
        return exchange(request).await;
    };
    tokio::time::timeout(
        limit + Duration::from_secs(GRACE_SECONDS),
        exchange(request),
    )
    .await
    .unwrap_or(Err(Error::TimedOut))
}

async fn exchange(request: Request<'_>) -> Result<Vec<u8>, Error> {
    let loopback = is_loopback_url(request.endpoint);
    let mut command = tokio::process::Command::new("/usr/bin/curl");
    command
        .args(["-q", "--silent", "--show-error", "--fail-with-body"])
        .args(["--connect-timeout", "10"])
        .args(["--proto", if loopback { "=http,https" } else { "=https" }])
        .args(["--max-filesize", &request.max_bytes.to_string()])
        .args(["--header", "Content-Type: application/json"])
        .args(["--write-out", "\n%{http_code}", "--globoff"]);
    if let Some(limit) = request.max_time {
        command.args(["--max-time", &limit.as_secs_f64().to_string()]);
    }
    if loopback {
        command.args(["--noproxy", "*"]);
    }
    // Process arguments are visible to other programs, so headers go through
    // standard input as curl options, together with the body. curl limits the
    // length of such an option, so a body without headers goes in as it is.
    let input = if request.headers.is_empty() {
        if request.body.is_some() {
            command.args(["--data-binary", "@-"]);
        }
        request.body.unwrap_or_default().to_owned()
    } else {
        command.args(["--config", "-"]);
        options(request.headers, request.body)
    };
    let mut child = command
        .args(["--url", request.endpoint])
        .env_remove("OPENAI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OMLX_API_KEY")
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let missing = || io::Error::other("curl has no pipe");
    let mut stdin = child.stdin.take().ok_or_else(missing)?;
    let stdout = child.stdout.take().ok_or_else(missing)?;
    let mut stderr = child.stderr.take().ok_or_else(missing)?;
    stdin.write_all(input.as_bytes()).await?;
    drop(stdin);

    // Read both pipes at once, or curl could block on the one left waiting.
    let limit = request.max_bytes + STATUS_BYTES;
    let (mut raw, mut message) = (Vec::new(), Vec::new());
    tokio::try_join!(
        async {
            stdout.take(limit as u64 + 1).read_to_end(&mut raw).await?;
            if raw.len() > limit {
                return Err(Error::TooLarge);
            }
            Ok(())
        },
        async { Ok(stderr.read_to_end(&mut message).await?) }
    )?;
    let exit = child.wait().await?;
    if exit.code() == Some(EXIT_TOO_LARGE) {
        return Err(Error::TooLarge);
    }
    let (body, status) = split_status(&raw).unwrap_or((&[], 0));
    if !exit.success() || !(200..300).contains(&status) {
        return Err(Error::Failed(Failed {
            exit: exit.code(),
            status,
            body: body.to_vec(),
            message: String::from_utf8_lossy(&message).into_owned(),
        }));
    }
    Ok(body.to_vec())
}

/// The headers and body as lines of a curl configuration file. Its quoted
/// strings read the escapes JSON uses for quotes, backslashes and line breaks.
fn options(headers: &[String], body: Option<&str>) -> String {
    let quoted = |text: &str| serde_json::Value::from(text).to_string();
    headers
        .iter()
        .map(|header| format!("header = {}\n", quoted(header)))
        .chain(body.map(|body| format!("data-binary = {}\n", quoted(body))))
        .collect()
}

fn split_status(raw: &[u8]) -> Option<(&[u8], u16)> {
    let (body, [separator, digits @ ..]) = raw.split_last_chunk::<STATUS_BYTES>()?;
    if *separator != b'\n' || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some((body, std::str::from_utf8(digits).ok()?.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    /// Answer one request with `reply` and return what the client sent and got.
    /// Without a reply the server stays silent, and what the client sent is unknown.
    async fn exchange_with(
        reply: Option<String>,
        headers: &[String],
        body: Option<&str>,
        max_time: impl Into<Option<Duration>>,
    ) -> (String, Result<Vec<u8>, Error>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let endpoint = format!("http://{}/path", listener.local_addr().unwrap());
        let length = body.map_or(0, str::len);
        let silent = reply.is_none();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut received = Vec::new();
            loop {
                let end = received.windows(4).position(|part| part == b"\r\n\r\n");
                if end.is_some_and(|end| received.len() >= end + 4 + length) {
                    break;
                }
                assert_ne!(stream.read_buf(&mut received).await.unwrap(), 0);
            }
            match reply {
                // The client may hang up early on a reply it does not want.
                Some(reply) => drop(stream.write_all(reply.as_bytes()).await),
                None => std::future::pending().await,
            }
            String::from_utf8(received).unwrap()
        });
        let result = send(Request {
            endpoint: &endpoint,
            headers,
            body,
            max_time: max_time.into(),
            max_bytes: 1000,
        })
        .await;
        if silent {
            // On a busy Mac curl can give up before it connects, so nothing may ever arrive.
            server.abort();
            return (String::new(), result);
        }
        (server.await.unwrap(), result)
    }

    fn reply(status: &str, body: &str) -> Option<String> {
        let length = body.len();
        Some(format!(
            "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        ))
    }

    const TIME: Duration = Duration::from_secs(20);

    #[tokio::test]
    async fn a_request_without_a_limit_brings_its_reply() {
        let (_, result) = exchange_with(reply("200 OK", "{}"), &[], Some("{}"), None).await;
        assert!(result.is_ok_and(|body| body == b"{}"));
    }

    #[tokio::test]
    async fn sends_the_body_unchanged_with_and_without_headers() {
        let body = r#"{"text":"\"quoted\" \\ back\nslash\t – ü","n":1}"#;
        for headers in [vec![], vec!["Authorization: Bearer a\"b\\c".to_owned()]] {
            let (sent, result) =
                exchange_with(reply("200 OK", "{}"), &headers, Some(body), TIME).await;
            assert!(sent.starts_with("POST /path HTTP/1.1\r\n"), "{sent}");
            assert!(sent.contains("Content-Type: application/json\r\n"));
            assert!(headers.iter().all(|header| sent.contains(header)), "{sent}");
            assert_eq!(sent.split_once("\r\n\r\n").unwrap().1, body);
            assert!(result.is_ok_and(|reply| reply == b"{}"));
        }
        let (sent, result) = exchange_with(reply("200 OK", "[]"), &[], None, TIME).await;
        assert!(sent.starts_with("GET /path HTTP/1.1\r\n"), "{sent}");
        assert!(result.is_ok_and(|reply| reply == b"[]"));
    }

    #[tokio::test]
    async fn reports_the_status_and_body_of_a_refused_request() {
        for status in ["404 Not Found", "302 Found"] {
            let (_, result) = exchange_with(reply(status, "why"), &[], Some("{}"), TIME).await;
            let Err(Error::Failed(failed)) = result else {
                panic!("{status} must fail");
            };
            assert_eq!(failed.status.to_string(), status[..3]);
            assert_eq!(failed.body, b"why");
        }
    }

    #[tokio::test]
    async fn stops_at_the_size_limit_with_or_without_an_announced_length() {
        let (_, result) = exchange_with(reply("200 OK", &"x".repeat(1001)), &[], None, TIME).await;
        assert!(matches!(result, Err(Error::TooLarge)));
        let endless = format!("HTTP/1.1 200 OK\r\n\r\n{}", "x".repeat(1_000_000));
        let (_, result) = exchange_with(Some(endless), &[], None, TIME).await;
        assert!(matches!(result, Err(Error::TooLarge)));
        let (_, result) = exchange_with(reply("200 OK", &"x".repeat(1000)), &[], None, TIME).await;
        assert!(result.is_ok_and(|reply| reply.len() == 1000));
    }

    #[tokio::test]
    async fn gives_up_on_a_silent_server() {
        let (_, result) = exchange_with(None, &[], None, Duration::from_millis(300)).await;
        // curl's exit code for a request over its time limit.
        assert!(matches!(result, Err(Error::Failed(failed)) if failed.exit == Some(28)));
    }

    #[tokio::test]
    async fn refuses_plain_http_beyond_loopback() {
        let result = send(Request {
            endpoint: "http://example.invalid/",
            headers: &[],
            body: None,
            max_time: Some(TIME),
            max_bytes: 1000,
        })
        .await;
        // curl's exit code for a protocol it may not use.
        assert!(matches!(result, Err(Error::Failed(failed)) if failed.exit == Some(1)));
    }

    #[test]
    fn separates_curl_status_from_the_response_body() {
        let body = br#"{"status":"completed","output":[]}"#;
        let mut output = body.to_vec();
        output.extend_from_slice(b"\n200");
        assert_eq!(split_status(&output), Some((body.as_slice(), 200)));
        assert_eq!(split_status(b"\n000"), Some((b"".as_slice(), 0)));
        assert_eq!(split_status(body), None);
    }
}
