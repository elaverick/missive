//! Microsoft Graph sign-in and inbox retrieval for the Missive desktop client.
//!
//! Authentication uses OAuth 2.0 authorization code + PKCE in the user's
//! system browser. The callback listener binds localhost on an ephemeral port
//! and exists only for the duration of sign-in. Access and refresh tokens
//! are held only by the in-memory session.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use reqwest::blocking::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

const AUTHORITY: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0";
const GRAPH_ROOT: &str = "https://graph.microsoft.com/v1.0";
const SCOPES: &str = "openid profile offline_access User.Read Mail.Read";

#[derive(Clone)]
pub struct MicrosoftSession {
    pub email: String,
    pub display_name: String,
    client_id: String,
    access_token: String,
    refresh_token: Option<String>,
    expires_at: u64,
}

pub struct FetchedMessage {
    pub raw_mime: Vec<u8>,
    pub unread: bool,
}

impl MicrosoftSession {
    /// Refresh the delegated access token when it is close to expiry.
    pub fn refresh_if_needed(&mut self) -> Result<(), String> {
        let now = unix_now();
        if self.expires_at > now + 60 {
            return Ok(());
        }

        let refresh_token = self
            .refresh_token
            .as_deref()
            .ok_or_else(|| "Microsoft sign-in has expired. Please reconnect the account.".to_string())?;

        let client = http_client()?;
        let response = client
            .post(format!("{AUTHORITY}/token"))
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
                ("scope", SCOPES),
            ])
            .send()
            .map_err(|error| format!("Could not renew Microsoft sign-in: {error}"))?;
        let tokens = parse_token_response(response)?;
        self.access_token = tokens.access_token;
        if let Some(refresh) = tokens.refresh_token {
            self.refresh_token = Some(refresh);
        }
        self.expires_at = now + tokens.expires_in;
        Ok(())
    }

    /// Retrieve the newest messages from the Inbox as original RFC 822/MIME.
    ///
    /// The first implementation deliberately caps each sync batch. Subsequent
    /// work can introduce Graph delta links and background incremental sync.
    pub fn fetch_inbox(&mut self, limit: usize) -> Result<Vec<FetchedMessage>, String> {
        self.refresh_if_needed()?;
        let client = http_client()?;
        let mut page = Url::parse(&format!("{GRAPH_ROOT}/me/mailFolders/inbox/messages"))
            .map_err(|error| format!("Invalid Microsoft Graph URL: {error}"))?;
        page.query_pairs_mut()
            .append_pair("$top", &limit.clamp(1, 50).to_string())
            .append_pair("$orderby", "receivedDateTime desc")
            .append_pair("$select", "id,isRead");

        let mut messages = Vec::new();
        while messages.len() < limit {
            ensure_graph_url(&page)?;
            let response = client
                .get(page.clone())
                .bearer_auth(&self.access_token)
                .header("Prefer", "IdType=\"ImmutableId\"")
                .send()
                .map_err(|error| format!("Could not retrieve the Microsoft inbox: {error}"))?
                .error_for_status()
                .map_err(|error| format!("Microsoft Graph could not list inbox messages: {error}"))?;
            let page_data: Value = response
                .json()
                .map_err(|error| format!("Microsoft Graph returned an unreadable message list: {error}"))?;

            let entries = page_data
                .get("value")
                .and_then(Value::as_array)
                .ok_or_else(|| "Microsoft Graph returned an inbox response without messages.".to_string())?;

            for entry in entries {
                if messages.len() >= limit {
                    break;
                }
                let id = entry
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "Microsoft Graph returned a message without an identifier.".to_string())?;
                let unread = !entry.get("isRead").and_then(Value::as_bool).unwrap_or(false);

                let mut mime_url = Url::parse(&format!("{GRAPH_ROOT}/"))
                    .map_err(|error| format!("Invalid Microsoft Graph URL: {error}"))?;
                mime_url
                    .path_segments_mut()
                    .map_err(|_| "Could not construct a Microsoft Graph message URL.".to_string())?
                    .extend(["me", "messages", id, "$value"]);

                let raw_mime = client
                    .get(mime_url)
                    .bearer_auth(&self.access_token)
                    .header("Prefer", "IdType=\"ImmutableId\"")
                    .send()
                    .map_err(|error| format!("Could not download a message from Microsoft Graph: {error}"))?
                    .error_for_status()
                    .map_err(|error| format!("Microsoft Graph could not download a message: {error}"))?
                    .bytes()
                    .map_err(|error| format!("Could not read a message from Microsoft Graph: {error}"))?
                    .to_vec();

                if !raw_mime.is_empty() {
                    messages.push(FetchedMessage { raw_mime, unread });
                }
            }

            let Some(next_link) = page_data.get("@odata.nextLink").and_then(Value::as_str) else {
                break;
            };
            page = Url::parse(next_link)
                .map_err(|error| format!("Microsoft Graph returned an invalid page link: {error}"))?;
        }

        Ok(messages)
    }
}

struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
}

fn parse_token_response(response: reqwest::blocking::Response) -> Result<TokenResponse, String> {
    let status = response.status();
    let payload: Value = response
        .json()
        .map_err(|error| format!("Microsoft authentication returned an unreadable response ({status}): {error}"))?;
    if !status.is_success() {
        let description = payload
            .get("error_description")
            .and_then(Value::as_str)
            .unwrap_or("Microsoft rejected the authentication request.");
        return Err(description.to_string());
    }

    let access_token = payload
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| "Microsoft did not return an access token.".to_string())?
        .to_string();
    let refresh_token = payload
        .get("refresh_token")
        .and_then(Value::as_str)
        .map(str::to_string);
    let expires_in = payload
        .get("expires_in")
        .and_then(Value::as_u64)
        .unwrap_or(3600);

    Ok(TokenResponse {
        access_token,
        refresh_token,
        expires_in,
    })
}

fn http_client() -> Result<Client, String> {
    Client::builder()
        .user_agent(concat!("Missive/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| format!("Could not prepare the Microsoft connection: {error}"))
}

fn ensure_graph_url(url: &Url) -> Result<(), String> {
    if url.scheme() != "https" || url.host_str() != Some("graph.microsoft.com") {
        return Err("Microsoft Graph returned a page link outside graph.microsoft.com.".to_string());
    }
    Ok(())
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Resolve the Microsoft public-client ID.
///
/// GitHub Actions supplies this at build time through the repository variable.
/// A runtime environment override is retained for local development.
fn resolve_client_id(runtime: Option<&str>, build_time: Option<&str>) -> String {
    runtime
        .filter(|value| !value.trim().is_empty())
        .or_else(|| build_time.filter(|value| !value.trim().is_empty()))
        .unwrap_or_default()
        .trim()
        .to_string()
}

pub fn configured_client_id() -> String {
    let runtime = std::env::var("MISSIVE_MICROSOFT_CLIENT_ID").ok();
    resolve_client_id(runtime.as_deref(), option_env!("MISSIVE_MICROSOFT_CLIENT_ID"))
}

/// Begin sign-in without blocking the egui event loop.
pub fn begin_sign_in(client_id: String) -> Result<Receiver<Result<MicrosoftSession, String>>, String> {
    let client_id = client_id.trim().to_string();
    if client_id.is_empty() {
        return Err("Microsoft sign-in is not configured. Set the MISSIVE_MICROSOFT_CLIENT_ID GitHub Actions variable for release builds, or provide it as an environment variable when running a local build.".to_string());
    }

    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("missive-microsoft-sign-in".to_string())
        .spawn(move || {
            let result = sign_in(&client_id);
            let _ = sender.send(result);
        })
        .map_err(|error| format!("Could not start Microsoft sign-in: {error}"))?;
    Ok(receiver)
}

/// Begin a background Inbox fetch using a copy of the in-memory session.
pub fn begin_inbox_fetch(
    mut session: MicrosoftSession,
    limit: usize,
) -> Result<Receiver<Result<(MicrosoftSession, Vec<FetchedMessage>), String>>, String> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("missive-microsoft-inbox".to_string())
        .spawn(move || {
            let result = session.fetch_inbox(limit).map(|messages| (session, messages));
            let _ = sender.send(result);
        })
        .map_err(|error| format!("Could not start the Microsoft inbox sync: {error}"))?;
    Ok(receiver)
}

fn sign_in(client_id: &str) -> Result<MicrosoftSession, String> {
    let listener = TcpListener::bind(("localhost", 0))
        .map_err(|error| format!("Could not open the local Microsoft sign-in callback: {error}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("Could not prepare the local sign-in callback: {error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| format!("Could not read the local sign-in port: {error}"))?
        .port();
    let redirect_uri = format!("http://localhost:{port}");

    let mut random = [0_u8; 32];
    getrandom::fill(&mut random)
        .map_err(|error| format!("Could not generate a secure Microsoft sign-in challenge: {error}"))?;
    let verifier = URL_SAFE_NO_PAD.encode(random);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));

    let mut state_bytes = [0_u8; 32];
    getrandom::fill(&mut state_bytes)
        .map_err(|error| format!("Could not generate Microsoft sign-in state: {error}"))?;
    let state = URL_SAFE_NO_PAD.encode(state_bytes);

    let mut authorize = Url::parse(&format!("{AUTHORITY}/authorize"))
        .map_err(|error| format!("Invalid Microsoft authorization endpoint: {error}"))?;
    authorize.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("response_mode", "query")
        .append_pair("scope", SCOPES)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state);

    webbrowser::open(authorize.as_str())
        .map_err(|error| format!("Could not open the OS default browser for Microsoft sign-in: {error}"))?;

    let code = wait_for_authorization_code(&listener, port, &state)?;
    let client = http_client()?;
    let response = client
        .post(format!("{AUTHORITY}/token"))
        .form(&[
            ("client_id", client_id.to_string()),
            ("grant_type", "authorization_code".to_string()),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("code_verifier", verifier),
            ("scope", SCOPES.to_string()),
        ])
        .send()
        .map_err(|error| format!("Could not complete Microsoft sign-in: {error}"))?;
    let tokens = parse_token_response(response)?;

    let profile_response = client
        .get(format!("{GRAPH_ROOT}/me?$select=displayName,mail,userPrincipalName"))
        .bearer_auth(&tokens.access_token)
        .send()
        .map_err(|error| format!("Could not identify the signed-in Microsoft account: {error}"))?
        .error_for_status()
        .map_err(|error| format!("Microsoft Graph could not identify the signed-in account: {error}"))?;
    let profile: Value = profile_response
        .json()
        .map_err(|error| format!("Microsoft Graph returned an unreadable account profile: {error}"))?;
    let email = profile
        .get("mail")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .or_else(|| profile.get("userPrincipalName").and_then(Value::as_str))
        .ok_or_else(|| "Microsoft did not return an email address for this account.".to_string())?
        .to_string();
    let display_name = profile
        .get("displayName")
        .and_then(Value::as_str)
        .unwrap_or(&email)
        .to_string();

    Ok(MicrosoftSession {
        email,
        display_name,
        client_id: client_id.to_string(),
        access_token: tokens.access_token,
        refresh_token: tokens.refresh_token,
        expires_at: unix_now() + tokens.expires_in,
    })
}

fn wait_for_authorization_code(
    listener: &TcpListener,
    port: u16,
    expected_state: &str,
) -> Result<String, String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(300);
    while std::time::Instant::now() < deadline {
        match listener.accept() {
            Ok((mut stream, address)) => {
                if !address.ip().is_loopback() {
                    continue;
                }
                match read_callback(&mut stream, port, expected_state) {
                    Ok(Some(code)) => return Ok(code),
                    Ok(None) => continue,
                    Err(error) => return Err(error),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(format!("The Microsoft sign-in callback failed: {error}")),
        }
    }
    Err("Microsoft sign-in timed out. Please try connecting the account again.".to_string())
}

fn read_callback(
    stream: &mut TcpStream,
    port: u16,
    expected_state: &str,
) -> Result<Option<String>, String> {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|error| format!("Could not read the Microsoft sign-in response: {error}"))?;
    let mut request = [0_u8; 8192];
    let size = stream
        .read(&mut request)
        .map_err(|error| format!("Could not read the Microsoft sign-in response: {error}"))?;
    let line = String::from_utf8_lossy(&request[..size])
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
    let mut fields = line.split_whitespace();
    let method = fields.next().unwrap_or_default();
    let target = fields.next().unwrap_or_default();
    if method != "GET" || !target.starts_with('/') {
        write_callback_response(stream, 400, "This sign-in response was not recognised.")?;
        return Ok(None);
    }

    let callback = Url::parse(&format!("http://localhost:{port}{target}"))
        .map_err(|error| format!("Microsoft returned an invalid sign-in response: {error}"))?;
    if callback.path() != "/" {
        write_callback_response(stream, 404, "This sign-in address is no longer active.")?;
        return Ok(None);
    }
    let query: std::collections::HashMap<String, String> =
        callback.query_pairs().into_owned().collect();
    let returned_state = query.get("state").map(String::as_str).unwrap_or_default();
    if returned_state != expected_state {
        write_callback_response(stream, 400, "The sign-in response could not be verified. Return to Missive and try again.")?;
        return Ok(None);
    }
    if let Some(error) = query.get("error") {
        let description = query
            .get("error_description")
            .cloned()
            .unwrap_or_else(|| error.clone());
        write_callback_response(stream, 200, "Microsoft sign-in was not completed. You can return to Missive.")?;
        return Err(description);
    }
    let code = query
        .get("code")
        .filter(|value| !value.is_empty())
        .cloned();
    write_callback_response(stream, 200, "Microsoft sign-in received. You can return to Missive and close this tab.")?;
    code.ok_or_else(|| "Microsoft did not return an authorization code.".to_string()).map(Some)
}

fn write_callback_response(stream: &mut TcpStream, status: u16, message: &str) -> Result<(), String> {
    let page = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Missive sign-in</title><style>body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#fdfbf2;color:#2a2823;font:15px system-ui,sans-serif}}main{{max-width:28rem;padding:3rem;text-align:center}}h1{{font:normal 28px Georgia,serif}}p{{color:#77746b;line-height:1.6}}</style><main><h1>Return to Missive</h1><p>{message}</p></main></html>"
    );
    let reason = if status == 200 { "OK" } else if status == 404 { "Not Found" } else { "Bad Request" };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{}",
        page.len(),
        page
    );
    stream
        .write_all(response.as_bytes())
        .map_err(|error| format!("Could not finish the Microsoft sign-in callback: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn callback_result(target: &str, state: &str) -> Option<String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut browser = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut callback, _) = listener.accept().unwrap();
        write!(
            browser,
            "GET {target} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        read_callback(&mut callback, port, state).unwrap()
    }

    #[test]
    fn graph_links_are_limited_to_the_graph_service() {
        let valid = Url::parse("https://graph.microsoft.com/v1.0/me/messages").unwrap();
        assert!(ensure_graph_url(&valid).is_ok());

        for invalid in [
            "http://graph.microsoft.com/v1.0/me/messages",
            "https://example.com/v1.0/me/messages",
            "https://graph.microsoft.com.example.com/v1.0/me/messages",
        ] {
            assert!(ensure_graph_url(&Url::parse(invalid).unwrap()).is_err());
        }
    }

    #[test]
    fn callback_requires_the_root_path_and_matching_state() {
        assert_eq!(
            callback_result("/?code=auth-code&state=correct", "correct"),
            Some("auth-code".to_string())
        );
        assert_eq!(
            callback_result("/?code=auth-code&state=incorrect", "correct"),
            None
        );
        assert_eq!(
            callback_result("/unexpected?code=auth-code&state=correct", "correct"),
            None
        );
    }

    #[test]
    fn token_response_requires_an_access_token() {
        let payload = serde_json::json!({
            "access_token": "access",
            "refresh_token": "refresh",
            "expires_in": 3600
        });
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 2048];
            let _ = stream.read(&mut request).unwrap();
            let body = payload.to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });

        let response = Client::new()
            .post(format!("http://{address}/token"))
            .send()
            .unwrap();
        let tokens = parse_token_response(response).unwrap();
        server.join().unwrap();
        assert_eq!(tokens.access_token, "access");
        assert_eq!(tokens.refresh_token.as_deref(), Some("refresh"));
        assert_eq!(tokens.expires_in, 3600);
    }

    #[test]
    fn client_id_prefers_nonempty_runtime_override_then_build_time_value() {
        assert_eq!(
            resolve_client_id(Some(" runtime-id "), Some("build-id")),
            "runtime-id"
        );
        assert_eq!(
            resolve_client_id(Some("  "), Some(" build-id ")),
            "build-id"
        );
        assert_eq!(resolve_client_id(None, Some("build-id")), "build-id");
        assert_eq!(resolve_client_id(None, None), "");
        assert_eq!(resolve_client_id(Some(" "), Some(" ")), "");
    }

    #[test]
    fn requested_permissions_remain_read_only() {
        assert!(SCOPES.split_whitespace().any(|scope| scope == "Mail.Read"));
        assert!(SCOPES.split_whitespace().any(|scope| scope == "User.Read"));
        assert!(SCOPES.split_whitespace().any(|scope| scope == "offline_access"));
        assert!(!SCOPES.split_whitespace().any(|scope| scope == "Mail.ReadWrite"));
        assert!(!SCOPES.split_whitespace().any(|scope| scope == "Mail.Send"));
    }
}
