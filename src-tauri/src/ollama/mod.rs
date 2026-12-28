//! Translation by a model on this computer, through Ollama's local HTTP API.
//!
//! Whisper (or another local engine) writes what was said; each caption it produces is handed
//! to [`spawn`]'s worker, which shows the original at once and then streams the translation
//! into the same turn, so the first words appear before the model has finished. Nothing leaves
//! the computer: the address is the loopback one, and `http::loopback` refuses a proxy.

use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::errors::{AppError, id};
use crate::furigana::{self, RubySeg};
use crate::realtime::Events;
use crate::types::{Caption, Origin, SessionState, StatusUpdate};

pub const DEFAULT_MODEL: &str = "qwen2.5:7b";
pub const DEFAULT_URL: &str = "http://127.0.0.1:11434";
/// How long Ollama keeps the model in memory after a request.
const KEEP_ALIVE: &str = "30m";
/// The longest translation of one caption, in tokens: a caption is a sentence or two.
const MAX_TOKENS: u32 = 320;
/// Earlier captions given to the model as context, so names and pronouns stay the same.
const CONTEXT_PAIRS: usize = 2;
/// The fewest milliseconds between two partial translations sent to the windows.
const EMIT_EVERY: Duration = Duration::from_millis(60);

/// Where Ollama is, which model translates, and into what.
#[derive(Debug, Clone)]
pub struct Config {
    pub url: String,
    pub model: String,
    /// The target language as the model is told it: "French", "Japanese".
    pub target: String,
}

impl Config {
    pub fn new(model: Option<&str>, target_code: &str) -> Self {
        let model = model.map(str::trim).filter(|m| !m.is_empty());
        Self {
            url: DEFAULT_URL.to_owned(),
            model: model.unwrap_or(DEFAULT_MODEL).to_owned(),
            target: language_name(target_code),
        }
    }
}

/// A language's English name, from the catalogue the interface uses; the code when unknown.
pub fn language_name(code: &str) -> String {
    static NAMES: OnceLock<HashMap<String, String>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let catalog: Value = serde_json::from_str(include_str!("../../../src/lib/languages.json"))
            .unwrap_or_default();
        catalog["languages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| {
                Some((
                    row["code"].as_str()?.to_owned(),
                    row["english"].as_str()?.to_owned(),
                ))
            })
            .collect()
    });
    names.get(code).cloned().unwrap_or_else(|| code.to_owned())
}

/// A caption from the speech engine, to be translated. A job that is not final is replaced by
/// the next one of its turn; a final one with no text withdraws the turn.
#[derive(Debug, Clone)]
pub struct Job {
    pub turn: u64,
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub final_: bool,
}

fn client(timeout: Option<Duration>) -> Result<reqwest::Client> {
    let mut builder = crate::http::loopback().connect_timeout(Duration::from_secs(3));
    if let Some(timeout) = timeout {
        builder = builder.timeout(timeout);
    }
    builder
        .build()
        .context("Could not create the Ollama client")
}

/// Whether `installed` (a name from `/api/tags`) is the model the operator chose.
fn is_model(installed: &str, wanted: &str) -> bool {
    installed == wanted || (!wanted.contains(':') && installed == format!("{wanted}:latest"))
}

/// The models Ollama has, by name. An error when it does not answer.
async fn tags(url: &str) -> Result<Vec<String>> {
    let response = client(Some(Duration::from_secs(5)))?
        .get(format!("{url}/api/tags"))
        .send()
        .await
        .map_err(|_| {
            anyhow::anyhow!("Ollama is not running at {url}. Start it with `ollama serve`")
        })?;
    let tags: Value = serde_json::from_slice(&response.bytes().await.unwrap_or_default())
        .context("Ollama sent an unreadable list of models")?;
    Ok(tags["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["name"].as_str().map(str::to_owned))
        .collect())
}

/// Whether the model can write text. Embedding models cannot, and Ollama says so in the
/// capabilities of `/api/show`; one that does not say (an older Ollama) is let through.
async fn writes_text(url: &str, model: &str) -> bool {
    let Ok(client) = client(Some(Duration::from_secs(5))) else {
        return true;
    };
    let Ok(response) = client
        .post(format!("{url}/api/show"))
        .body(json!({ "model": model }).to_string())
        .send()
        .await
    else {
        return true;
    };
    let Ok(bytes) = response.bytes().await else {
        return true;
    };
    can_write_text(&serde_json::from_slice(&bytes).unwrap_or_default())
}

/// Whether what `/api/show` says of a model lets it write text: it lists `completion` among its
/// capabilities, or does not list capabilities at all (an older Ollama).
fn can_write_text(shown: &Value) -> bool {
    shown["capabilities"]
        .as_array()
        .is_none_or(|caps| caps.iter().any(|c| c == "completion"))
}

/// What the operator can choose from: whether Ollama answers, and the models of it that write
/// text, by name.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub running: bool,
    pub models: Vec<String>,
}

pub async fn installed(url: &str) -> Installed {
    let Ok(mut names) = tags(url).await else {
        return Installed {
            running: false,
            models: Vec::new(),
        };
    };
    names.sort();
    let writes =
        futures_util::future::join_all(names.iter().map(|name| writes_text(url, name))).await;
    let models = names
        .into_iter()
        .zip(writes)
        .filter_map(|(name, writes)| writes.then_some(name))
        .collect();
    Installed {
        running: true,
        models,
    }
}

/// Before a session starts: Ollama answers, and has the model.
pub async fn check(config: &Config) -> Result<()> {
    let installed = tags(&config.url).await?;
    if !installed.iter().any(|name| is_model(name, &config.model)) {
        bail!(
            "Ollama does not have the model {0}. Install it with `ollama pull {0}`",
            config.model
        );
    }
    Ok(())
}

/// Load the model into memory ahead of the first caption.
pub async fn warm_up(config: &Config) {
    let Ok(client) = client(Some(Duration::from_secs(120))) else {
        return;
    };
    let _ = client
        .post(format!("{}/api/generate", config.url))
        .body(json!({ "model": config.model, "keep_alive": KEEP_ALIVE }).to_string())
        .send()
        .await;
}

fn request(config: &Config, history: &VecDeque<(String, String)>, text: &str) -> Value {
    let system = format!(
        "You are a live-caption translator. Translate the user's text into {0}. \
         Reply with the translation only: no quotes, notes or explanations. Keep names as they \
         are. If the text is already in {0}, repeat it.",
        config.target
    );
    let mut messages = vec![json!({ "role": "system", "content": system })];
    for (said, translated) in history {
        messages.push(json!({ "role": "user", "content": said }));
        messages.push(json!({ "role": "assistant", "content": translated }));
    }
    messages.push(json!({ "role": "user", "content": text }));
    json!({
        "model": config.model,
        "messages": messages,
        "stream": true,
        "think": false,
        "keep_alive": KEEP_ALIVE,
        "options": { "temperature": 0, "num_predict": MAX_TOKENS },
    })
}

/// One line of Ollama's streamed answer: the words it adds, and whether it is the last.
fn read_line(line: &str) -> Result<(String, bool)> {
    let value: Value = serde_json::from_str(line).context("Ollama sent an unreadable answer")?;
    if let Some(error) = value["error"].as_str() {
        bail!("Ollama: {error}");
    }
    Ok((
        value["message"]["content"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        value["done"].as_bool().unwrap_or(false),
    ))
}

/// What the worker needs to place a caption.
struct Sink<'a, E> {
    events: &'a E,
    origin: Origin,
}

impl<E: Events> Sink<'_, E> {
    fn emit(&self, job: &Job, text: &str, final_: bool, ruby: Option<&[RubySeg]>) {
        self.events.caption(Caption {
            turn_id: job.turn,
            text,
            source_text: &job.text,
            final_,
            origin: self.origin,
            lane: 0,
            start_ms: job.start_ms,
            end_ms: job.end_ms,
            detected_language: None,
            source_ruby: ruby,
        });
    }
}

enum Outcome {
    Done(String),
    /// A newer caption arrived while this one was still a preview, or the session ended.
    Superseded,
}

/// Stream the translation of `job`, calling `partial` with the text so far. A preview gives
/// way to anything newer; a final one is finished.
async fn translate(
    config: &Config,
    history: &VecDeque<(String, String)>,
    job: &Job,
    rx: &mut UnboundedReceiver<Job>,
    pending: &mut VecDeque<Job>,
    cancel: &CancellationToken,
    mut partial: impl FnMut(&str),
) -> Result<Outcome> {
    let mut response = client(None)?
        .post(format!("{}/api/chat", config.url))
        .body(request(config, history, &job.text).to_string())
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("Ollama stopped answering at {}", config.url))?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        bail!("Ollama answered {status}: {}", body.trim());
    }
    let mut text = String::new();
    let mut buffer = String::new();
    let mut last = Instant::now() - EMIT_EVERY;
    loop {
        let chunk = tokio::select! {
            () = cancel.cancelled() => return Ok(Outcome::Superseded),
            newer = rx.recv(), if !job.final_ => {
                if let Some(newer) = newer {
                    pending.push_back(newer);
                }
                return Ok(Outcome::Superseded);
            }
            chunk = response.chunk() => chunk.map_err(|_| anyhow::anyhow!("Ollama stopped answering"))?,
        };
        let Some(chunk) = chunk else { break };
        buffer.push_str(&String::from_utf8_lossy(&chunk));
        let mut done = false;
        while let Some(end) = buffer.find('\n') {
            let line: String = buffer.drain(..=end).collect();
            if line.trim().is_empty() {
                continue;
            }
            let (words, finished) = read_line(&line)?;
            text.push_str(&words);
            done |= finished;
        }
        if last.elapsed() >= EMIT_EVERY && !text.trim().is_empty() {
            partial(text.trim());
            last = Instant::now();
        }
        if done {
            break;
        }
    }
    Ok(Outcome::Done(text.trim().to_owned()))
}

/// The translator of one source: send it a [`Job`] for each caption the speech engine makes.
/// It ends when the sender is dropped and what was sent has been captioned, or at `cancel`.
pub fn spawn<E: Events + 'static>(
    events: E,
    origin: Origin,
    config: Config,
    cancel: CancellationToken,
) -> (UnboundedSender<Job>, JoinHandle<()>) {
    let (tx, rx) = unbounded_channel();
    let handle = tokio::spawn(run(events, origin, config, rx, cancel));
    (tx, handle)
}

async fn run<E: Events>(
    events: E,
    origin: Origin,
    config: Config,
    mut rx: UnboundedReceiver<Job>,
    cancel: CancellationToken,
) {
    let sink = Sink {
        events: &events,
        origin,
    };
    tokio::task::spawn_blocking(furigana::warm_up);
    tokio::spawn({
        let config = config.clone();
        async move { warm_up(&config).await }
    });
    let mut history: VecDeque<(String, String)> = VecDeque::new();
    let mut pending: VecDeque<Job> = VecDeque::new();
    // The translation already on screen for a turn, kept while its next preview is made.
    let mut shown: (u64, String) = (0, String::new());
    let mut warned = false;
    loop {
        let job = match pending.pop_front() {
            Some(job) => job,
            None => tokio::select! {
                () = cancel.cancelled() => break,
                job = rx.recv() => match job { Some(job) => job, None => break },
            },
        };
        while let Ok(job) = rx.try_recv() {
            pending.push_back(job);
        }
        // A preview of a turn that has been heard again is out of date before it is translated.
        if !job.final_ && pending.iter().any(|later| later.turn == job.turn) {
            continue;
        }
        if job.text.trim().is_empty() {
            sink.emit(&job, "", job.final_, None);
            continue;
        }
        let ruby = furigana::annotate(&job.text);
        let ruby = ruby.as_deref();
        if shown.0 != job.turn {
            shown = (job.turn, String::new());
        }
        // The original, at once, with whatever translation of this turn is already there.
        sink.emit(&job, &shown.1, false, ruby);
        let began = Instant::now();
        let result = translate(
            &config,
            &history,
            &job,
            &mut rx,
            &mut pending,
            &cancel,
            |text| {
                sink.emit(&job, text, false, ruby);
            },
        )
        .await;
        match result {
            Ok(Outcome::Done(text)) => {
                tracing::debug!(
                    turn = job.turn,
                    ms = began.elapsed().as_millis(),
                    "translated"
                );
                if job.final_ {
                    sink.emit(&job, &text, true, ruby);
                    history.push_back((job.text.clone(), text));
                    if history.len() > CONTEXT_PAIRS {
                        history.pop_front();
                    }
                    shown = (0, String::new());
                } else {
                    sink.emit(&job, &text, false, ruby);
                    shown = (job.turn, text);
                }
            }
            Ok(Outcome::Superseded) => {
                if cancel.is_cancelled() {
                    break;
                }
            }
            Err(error) => {
                if !warned {
                    tracing::warn!(%error, "translation by Ollama failed");
                    warned = true;
                    // Say so on the status line: captions that stay in the spoken language
                    // look like a working translator that has nothing to translate.
                    events.status(StatusUpdate::source(
                        origin,
                        SessionState::Running,
                        Some(AppError::with(id::TRANSLATION_FAILED, &error)),
                    ));
                }
                // The words as they were said are better than a blank caption.
                if job.final_ {
                    sink.emit(&job, &job.text, true, ruby);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::realtime::test_support::{Event, recorder, unread};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// A loopback Ollama: answers `/api/tags` with `models`, and `/api/chat` (and
    /// `/api/generate`) by streaming `words` one line each.
    async fn serve(models: &'static [&'static str], words: &'static [&'static str]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut request = vec![0u8; 16_384];
                    let n = socket.read(&mut request).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&request[..n]).to_string();
                    let body = if head.starts_with("GET /api/tags") {
                        json!({ "models": models.iter().map(|m| json!({ "name": m })).collect::<Vec<_>>() })
                            .to_string()
                    } else if head.contains("/api/chat") {
                        let mut lines: Vec<String> = words
                            .iter()
                            .map(|w| {
                                json!({ "message": { "content": w }, "done": false }).to_string()
                            })
                            .collect();
                        lines.push(
                            json!({ "message": { "content": "" }, "done": true }).to_string(),
                        );
                        lines.join("\n") + "\n"
                    } else {
                        "{}".to_owned()
                    };
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(reply.as_bytes()).await;
                });
            }
        });
        url
    }

    fn config(url: String) -> Config {
        Config {
            url,
            model: "qwen2.5:7b".into(),
            target: "French".into(),
        }
    }

    #[test]
    fn a_model_without_a_tag_means_latest() {
        assert!(is_model("qwen2.5:7b", "qwen2.5:7b"));
        assert!(is_model("gemma3:latest", "gemma3"));
        assert!(!is_model("gemma3:4b", "gemma3"));
    }

    #[test]
    fn languages_are_named_in_english() {
        assert_eq!(language_name("fr"), "French");
        assert_eq!(language_name("ja"), "Japanese");
        assert_eq!(language_name("zz"), "zz");
    }

    #[tokio::test]
    async fn check_names_what_is_missing() {
        let up = serve(&["gemma3:latest"], &[]).await;
        let error = check(&config(up)).await.unwrap_err().to_string();
        assert!(error.contains("ollama pull qwen2.5:7b"), "{error}");
        let down = Config {
            url: "http://127.0.0.1:1".into(),
            ..config(String::new())
        };
        assert!(
            check(&down)
                .await
                .unwrap_err()
                .to_string()
                .contains("ollama serve")
        );
        let ready = serve(&["qwen2.5:7b"], &[]).await;
        check(&config(ready)).await.unwrap();
    }

    #[tokio::test]
    async fn the_original_comes_first_and_the_translation_follows_in_the_same_turn() {
        let url = serve(&["qwen2.5:7b"], &["Bon", "jour ", "le monde"]).await;
        let (events, mut reports) = recorder();
        let (jobs, worker) = spawn(
            events,
            Origin::Microphone,
            config(url),
            CancellationToken::new(),
        );
        jobs.send(Job {
            turn: 7,
            text: "Hello world".into(),
            start_ms: 0,
            end_ms: 900,
            final_: true,
        })
        .unwrap();
        drop(jobs);
        worker.await.unwrap();
        let reports = unread(&mut reports);
        assert!(
            reports
                .iter()
                .all(|r| r.turn_id == 7 && r.source_text == "Hello world")
        );
        let first = &reports[0];
        assert!(matches!(&first.event, Event::Caption { text, final_: false } if text.is_empty()));
        assert_eq!(reports.last().unwrap().line(), Some("Bonjour le monde"));
    }

    #[tokio::test]
    async fn a_failure_keeps_the_words_as_they_were_said() {
        let (events, mut reports) = recorder();
        let down = Config {
            url: "http://127.0.0.1:1".into(),
            ..config(String::new())
        };
        let (jobs, worker) = spawn(events, Origin::System, down, CancellationToken::new());
        jobs.send(Job {
            turn: 1,
            text: "こんにちは".into(),
            start_ms: 0,
            end_ms: 500,
            final_: true,
        })
        .unwrap();
        drop(jobs);
        worker.await.unwrap();
        let reported = unread(&mut reports);
        assert_eq!(reported.last().unwrap().line(), Some("こんにちは"));
        // And the operator is told, once, that the words are not translated.
        let told: Vec<_> = reported
            .iter()
            .filter(|report| {
                matches!(&report.event, Event::Status(SessionState::Running, Some(id))
                    if *id == crate::errors::id::TRANSLATION_FAILED)
            })
            .collect();
        assert_eq!(told.len(), 1);
    }

    #[test]
    fn only_a_model_that_completes_text_translates() {
        assert!(can_write_text(
            &json!({ "capabilities": ["completion", "tools"] })
        ));
        assert!(can_write_text(
            &json!({ "capabilities": ["completion", "vision"] })
        ));
        assert!(!can_write_text(&json!({ "capabilities": ["embedding"] })));
        assert!(!can_write_text(&json!({ "capabilities": [] })));
        // An Ollama that does not say what a model can do gets the benefit of the doubt, and so
        // does an answer that is not what was asked for.
        assert!(can_write_text(&json!({ "details": {} })));
        assert!(can_write_text(&Value::Null));
    }

    /// A loopback Ollama that streams `T:<text>` one word-sized line at a time, `pause` apart,
    /// and keeps what it was asked to translate, in order.
    async fn serve_slowly(
        pause: Duration,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let log = asked.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let log = log.clone();
                tokio::spawn(async move {
                    let mut request = vec![0u8; 16_384];
                    let n = socket.read(&mut request).await.unwrap_or(0);
                    let text = String::from_utf8_lossy(&request[..n]).to_string();
                    if !text.contains("/api/chat") {
                        let _ = socket
                            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                            .await;
                        return;
                    }
                    let body: Value = text
                        .split_once("\r\n\r\n")
                        .and_then(|(_, body)| serde_json::from_str(body).ok())
                        .unwrap_or_default();
                    let said = body["messages"]
                        .as_array()
                        .and_then(|m| m.last())
                        .and_then(|m| m["content"].as_str())
                        .unwrap_or_default()
                        .to_owned();
                    log.lock().unwrap().push(said.clone());
                    let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                    if socket.write_all(head.as_bytes()).await.is_err() {
                        return;
                    }
                    let lines = [
                        json!({ "message": { "content": "T:" }, "done": false }),
                        json!({ "message": { "content": said }, "done": false }),
                        json!({ "message": { "content": "" }, "done": true }),
                    ];
                    for line in lines {
                        tokio::time::sleep(pause).await;
                        let data = format!("{line}\n");
                        let chunk = format!("{:x}\r\n{data}\r\n", data.len());
                        if socket.write_all(chunk.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                    let _ = socket.write_all(b"0\r\n\r\n").await;
                });
            }
        });
        (url, asked)
    }

    fn job(turn: u64, text: &str, final_: bool) -> Job {
        Job {
            turn,
            text: text.into(),
            start_ms: 0,
            end_ms: 1_000,
            final_,
        }
    }

    /// Wait until `condition` holds, or fail after a few seconds.
    async fn until(mut condition: impl FnMut() -> bool) {
        for _ in 0..300 {
            if condition() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("it did not happen in time");
    }

    #[tokio::test]
    async fn a_newer_caption_takes_over_from_a_preview_being_translated() {
        let (url, asked) = serve_slowly(Duration::from_millis(80)).await;
        let (events, mut reports) = recorder();
        let (jobs, worker) = spawn(
            events,
            Origin::Microphone,
            config(url),
            CancellationToken::new(),
        );
        jobs.send(job(1, "first", false)).unwrap();
        // The model is working on it when the next words of the turn arrive.
        until(|| asked.lock().unwrap().iter().any(|a| a == "first")).await;
        jobs.send(job(1, "second", true)).unwrap();
        drop(jobs);
        worker.await.unwrap();
        let reports = unread(&mut reports);
        let last = reports.last().unwrap();
        assert_eq!((last.turn_id, last.line()), (1, Some("T:second")));
        // Once the newer words are shown, the older ones never come back.
        let second_at = reports
            .iter()
            .position(|r| r.source_text == "second")
            .unwrap();
        assert!(
            reports[second_at..]
                .iter()
                .all(|r| r.source_text == "second")
        );
        // The model was stopped on the old words: not even a part of their translation shows.
        assert!(reports.iter().all(|r| !matches!(
            &r.event,
            Event::Caption { text, .. } if text == "T:first"
        )));
    }

    #[tokio::test]
    async fn a_preview_already_replaced_in_the_queue_is_not_translated() {
        let (url, asked) = serve_slowly(Duration::from_millis(5)).await;
        let (events, mut reports) = recorder();
        let (jobs, worker) = spawn(
            events,
            Origin::Microphone,
            config(url),
            CancellationToken::new(),
        );
        for text in ["a", "ab", "abc"] {
            jobs.send(job(4, text, false)).unwrap();
        }
        jobs.send(job(4, "abc", true)).unwrap();
        drop(jobs);
        worker.await.unwrap();
        // Only the words that stood at the end were asked for, once for the preview and once for
        // the final at most; the earlier previews were out of date before they were read.
        assert!(
            asked.lock().unwrap().iter().all(|a| a == "abc"),
            "{:?}",
            asked.lock().unwrap()
        );
        assert_eq!(unread(&mut reports).last().unwrap().line(), Some("T:abc"));
    }

    #[tokio::test]
    async fn a_final_caption_is_translated_even_while_newer_ones_wait() {
        let (url, _) = serve_slowly(Duration::from_millis(40)).await;
        let (events, mut reports) = recorder();
        let (jobs, worker) = spawn(
            events,
            Origin::Microphone,
            config(url),
            CancellationToken::new(),
        );
        jobs.send(job(1, "one", true)).unwrap();
        jobs.send(job(2, "two", false)).unwrap();
        jobs.send(job(2, "two!", true)).unwrap();
        jobs.send(job(3, "three", true)).unwrap();
        drop(jobs);
        worker.await.unwrap();
        let finals: Vec<_> = unread(&mut reports)
            .into_iter()
            .filter_map(|r| Some((r.turn_id, r.line()?.to_owned())))
            .collect();
        assert_eq!(
            finals,
            [
                (1, "T:one".to_owned()),
                (2, "T:two!".to_owned()),
                (3, "T:three".to_owned())
            ]
        );
    }

    #[tokio::test]
    async fn cancelling_ends_the_worker_without_waiting_for_the_model() {
        let (url, asked) = serve_slowly(Duration::from_secs(30)).await;
        let (events, mut reports) = recorder();
        let cancel = CancellationToken::new();
        let (jobs, worker) = spawn(events, Origin::Microphone, config(url), cancel.clone());
        jobs.send(job(1, "slow", true)).unwrap();
        until(|| !asked.lock().unwrap().is_empty()).await;
        cancel.cancel();
        tokio::time::timeout(Duration::from_secs(2), worker)
            .await
            .expect("the worker waited for the model")
            .unwrap();
        assert!(unread(&mut reports).iter().all(|r| r.line().is_none()));
        drop(jobs);
    }

    /// Against a real Ollama: `OLLAMA_MODEL=qwen3.5:9b cargo test live_ollama -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "needs a running Ollama and a model"]
    async fn live_ollama_translates_japanese_and_says_how_fast() {
        let model = std::env::var("OLLAMA_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.to_owned());
        let config = Config::new(Some(&model), "en");
        check(&config).await.unwrap();
        warm_up(&config).await;
        let (events, mut reports) = recorder();
        let (jobs, worker) = spawn(events, Origin::Microphone, config, CancellationToken::new());
        let began = Instant::now();
        jobs.send(Job {
            turn: 1,
            text: "今日は天気がいいので、公園に散歩に行きましょう。".into(),
            start_ms: 0,
            end_ms: 3_000,
            final_: true,
        })
        .unwrap();
        drop(jobs);
        worker.await.unwrap();
        let reports = unread(&mut reports);
        for report in &reports {
            println!(
                "{:>5} ms  {:?}",
                report.at.duration_since(began.into()).as_millis(),
                report.event
            );
        }
        let line = reports.last().unwrap().line().unwrap();
        println!("FINAL: {line}");
        assert!(line.to_lowercase().contains("park"), "{line}");
    }
}
