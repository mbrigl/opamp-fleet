//! The headless Chromium the tests of the bundled UI drive over the DevTools Protocol
//! (DEV-tests-nextest-sensor-chromium).
//!
//! [`Ui::open`] starts a browser of its own for one test, with a profile directory in a temporary
//! directory of its own, and loads the page from the Operator plane the test serves. It names the
//! executable to chromiumoxide itself: the path in `CHROME` when set, else `chromium` found on
//! `PATH` (§15). It starts Chromium with `--no-sandbox` and keeps chromiumoxide's default
//! arguments, `--disable-dev-shm-usage` among them. A missing browser fails the start and names
//! [`INSTALL`] (§17).
//!
//! From before the page loads, it records every `Runtime.exceptionThrown`, every
//! `Runtime.consoleAPICalled` of type `error`, and every `Log.entryAdded` of level `error` whose
//! source is not `network` (§18). [`Ui::finish`] fails on any of them and names each. A test that
//! fails for another reason names them too, as the browser is dropped while the test panics.
//!
//! A test waits for a state of the page through a promise evaluated in the page, under one bound
//! for the whole wait (§19): [`Ui::wait_for`] and [`Ui::download`].

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use chromiumoxide::cdp::browser_protocol::browser::{
    DownloadProgressState, EventDownloadProgress, SetDownloadBehaviorBehavior,
    SetDownloadBehaviorParams,
};
use chromiumoxide::cdp::browser_protocol::dom::SetFileInputFilesParams;
use chromiumoxide::cdp::browser_protocol::emulation::SetDeviceMetricsOverrideParams;
use chromiumoxide::cdp::browser_protocol::log::{EventEntryAdded, LogEntryLevel, LogEntrySource};
use chromiumoxide::cdp::js_protocol::runtime::{
    ConsoleApiCalledType, EvaluateParams, EventConsoleApiCalled, EventExceptionThrown, RemoteObject,
};
use chromiumoxide::listeners::EventStream;
use chromiumoxide::{Browser, BrowserConfig, Page};
use futures_util::{FutureExt as _, StreamExt as _};

/// The command that installs the browser the tests drive, in the Dev Container as its
/// `postCreateCommand` does.
pub const INSTALL: &str = "sudo apt-get install --no-install-recommends chromium";

/// The one bound of a wait for a state of the page: a page that works reaches each state in well
/// under a second, so only a defect reaches it.
// timed: the deadline of one wait for a state of the page, which only a defect reaches.
const BOUND: Duration = Duration::from_secs(20);

/// The bound of Chromium's start, up to the DevTools address on its stderr. chromiumoxide's own
/// 20 seconds are reached by a browser that works: in CI, beside the rest of the suite, a start
/// took 14 to 17 seconds, while one alone takes under a second. Only a browser that does not
/// start reaches this one.
// timed: the deadline of the browser's start, which only a browser that does not start reaches.
const START_BOUND: Duration = Duration::from_secs(90);

/// The bound of one DevTools request, a load of the page among them, which chromiumoxide would
/// otherwise hold to its own 30 seconds. A browser that works answers in well under a second, but
/// under CI's load its start took 14 to 17 seconds, and a request may stall as long. Only a
/// browser that hangs reaches this one. A wait for a state of the page stays under [`BOUND`].
// timed: the deadline of one DevTools request, which only a browser that hangs reaches.
const REQUEST_BOUND: Duration = Duration::from_secs(90);

/// The executable the tests start: the path `chrome` names when set, which is `CHROME`, else
/// `chromium` found on `PATH`. Never chromiumoxide's own detection, which takes Google Chrome
/// before Chromium (DEV-tests-nextest-sensor-chromium §15). Without one, the error names
/// [`INSTALL`] (§17).
pub fn executable(chrome: Option<OsString>) -> Result<PathBuf, String> {
    if let Some(chrome) = chrome {
        let path = PathBuf::from(chrome);
        return if path.is_file() {
            Ok(path)
        } else {
            Err(format!(
                "CHROME names {}, which is no file: install Chromium with `{INSTALL}`, or set \
                 CHROME to its executable",
                path.display()
            ))
        };
    }
    std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join("chromium"))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            format!(
                "no `chromium` on PATH and no CHROME set: install Chromium with `{INSTALL}`, or \
                 set CHROME to its executable"
            )
        })
}

/// The page errors of §18, as they arrive.
struct Recorder {
    exceptions: EventStream<EventExceptionThrown>,
    console: EventStream<EventConsoleApiCalled>,
    log: EventStream<EventEntryAdded>,
    errors: Vec<String>,
}

impl Recorder {
    /// Every error recorded so far, each named by its message. It reads what has arrived without
    /// waiting for more.
    fn drain(&mut self) -> &[String] {
        while let Some(Some(event)) = self.exceptions.next().now_or_never() {
            let details = &event.exception_details;
            let thrown = details.exception.as_ref().map(describe).unwrap_or_default();
            self.errors.push(format!(
                "Runtime.exceptionThrown: {} {thrown} at {}:{}:{}",
                details.text,
                details.url.as_deref().unwrap_or("?"),
                details.line_number,
                details.column_number
            ));
        }
        while let Some(Some(event)) = self.console.next().now_or_never() {
            if event.r#type == ConsoleApiCalledType::Error {
                let args: Vec<String> = event.args.iter().map(describe).collect();
                self.errors
                    .push(format!("console.error: {}", args.join(" ")));
            }
        }
        while let Some(Some(event)) = self.log.next().now_or_never() {
            let entry = &event.entry;
            if entry.level == LogEntryLevel::Error && entry.source != LogEntrySource::Network {
                self.errors.push(format!(
                    "Log.entryAdded ({}): {} at {}",
                    entry.source.as_ref(),
                    entry.text,
                    entry.url.as_deref().unwrap_or("?")
                ));
            }
        }
        &self.errors
    }
}

/// What a remote object shows of itself: its value, else its description.
fn describe(object: &RemoteObject) -> String {
    match (&object.value, &object.description) {
        (Some(serde_json::Value::String(text)), _) => text.clone(),
        (Some(value), _) => value.to_string(),
        (None, Some(description)) => description.clone(),
        (None, None) => format!("{:?}", object.r#type),
    }
}

/// One headless Chromium with the bundled UI loaded, for one test.
pub struct Ui {
    browser: Browser,
    page: Page,
    handler: tokio::task::JoinHandle<()>,
    recorder: Mutex<Recorder>,
    #[allow(dead_code)] // each browser-test binary uses a different subset of this helper
    downloads: EventStream<EventDownloadProgress>,
    _download_dir: tempfile::TempDir,
    _profile: tempfile::TempDir,
}

impl Ui {
    /// Starts Chromium as `CHROME` or `PATH` names it and loads `url`; panics with the reason,
    /// [`INSTALL`] among it, when the browser does not start.
    pub async fn open(url: &str) -> Ui {
        match Self::open_with(std::env::var_os("CHROME"), url).await {
            Ok(ui) => ui,
            Err(why) => panic!("{why}"),
        }
    }

    /// Starts the executable `chrome` names, as `CHROME` would, and loads `url`.
    pub async fn open_with(chrome: Option<OsString>, url: &str) -> Result<Ui, String> {
        let executable = executable(chrome)?;
        let profile = tempfile::tempdir().expect("the profile directory");
        let download_dir = tempfile::tempdir().expect("the download directory");
        let config = BrowserConfig::builder()
            .chrome_executable(&executable)
            .user_data_dir(profile.path())
            .no_sandbox()
            .launch_timeout(START_BOUND)
            .request_timeout(REQUEST_BOUND)
            .build()?;
        let (browser, mut handler) = Browser::launch(config).await.map_err(|e| {
            format!(
                "{} did not start ({e}): install Chromium with `{INSTALL}`, or set CHROME to \
                 its executable",
                executable.display()
            )
        })?;
        // The connection runs while the handler is polled. A message chromiumoxide cannot read is
        // dropped there, and the test goes on.
        let handler = tokio::spawn(async move { while handler.next().await.is_some() {} });

        browser
            .execute(
                SetDownloadBehaviorParams::builder()
                    .behavior(SetDownloadBehaviorBehavior::Allow)
                    .download_path(download_dir.path().display().to_string())
                    .events_enabled(true)
                    .build()
                    .expect("the download behaviour"),
            )
            .await
            .expect("set the download behaviour");
        let downloads = browser
            .event_listener::<EventDownloadProgress>()
            .await
            .expect("listen to downloads");
        let page = browser.new_page("about:blank").await.expect("a page");
        // Listening before the page loads, so an error of its first script is recorded too.
        let recorder = Recorder {
            exceptions: page.event_listener().await.expect("listen"),
            console: page.event_listener().await.expect("listen"),
            log: page.event_listener().await.expect("listen"),
            errors: Vec::new(),
        };
        page.enable_runtime().await.expect("Runtime.enable");
        page.enable_log().await.expect("Log.enable");
        page.goto(url).await.expect("load the UI");
        Ok(Ui {
            browser,
            page,
            handler,
            recorder: Mutex::new(recorder),
            downloads,
            _download_dir: download_dir,
            _profile: profile,
        })
    }

    /// The errors of the page recorded so far.
    fn errors(&self) -> Vec<String> {
        self.recorder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain()
            .to_vec()
    }

    /// The value of the expression `js`, evaluated in the page.
    pub async fn eval<T: serde::de::DeserializeOwned>(&self, js: &str) -> T {
        let params = EvaluateParams::builder()
            .expression(js)
            .await_promise(true)
            .return_by_value(true)
            .build()
            .expect("the evaluation");
        self.page
            .evaluate_expression(params)
            .await
            .unwrap_or_else(|e| panic!("evaluate {js}: {e}; page errors: {:#?}", self.errors()))
            .into_value()
            .unwrap_or_else(|e| panic!("the value of {js}: {e}"))
    }

    /// Waits until the expression `js` is true in the page, re-read after each change of the
    /// document and each `input` or `change` event, under [`BOUND`]. Panics naming `what`, the
    /// page's messages and its recorded errors, when the bound passes first, or as soon as the
    /// page throws an error it does not catch.
    #[allow(dead_code)] // each browser-test binary uses a different subset of this helper
    pub async fn wait_for(&self, what: &str, js: &str) {
        // The check runs once the event that woke it has been handled, so a handler that the
        // event runs has done its work. An error the page does not catch ends the wait at once.
        let promise = format!(
            "new Promise((resolve) => {{
               const holds = () => {{ try {{ return !!({js}); }} catch (e) {{ return false; }} }};
               if (holds()) return resolve(true);
               const end = (reached) => {{
                 observer.disconnect();
                 document.removeEventListener('input', check, true);
                 document.removeEventListener('change', check, true);
                 window.removeEventListener('error', thrown);
                 window.removeEventListener('unhandledrejection', thrown);
                 resolve(reached);
               }};
               const check = () => setTimeout(() => {{ if (holds()) end(true); }});
               const thrown = () => end(false);
               const observer = new MutationObserver(check);
               observer.observe(document, {{
                 subtree: true, childList: true, characterData: true, attributes: true }});
               document.addEventListener('input', check, true);
               document.addEventListener('change', check, true);
               window.addEventListener('error', thrown);
               window.addEventListener('unhandledrejection', thrown);
             }})"
        );
        let outcome = match tokio::time::timeout(BOUND, self.eval::<bool>(&promise)).await {
            Ok(true) => return,
            Ok(false) => "threw an error it did not catch".to_string(),
            Err(_) => format!("did not reach it within {BOUND:?}"),
        };
        // A round trip to the page, so each event sent before its answer has arrived.
        let _: bool = self.eval("true").await;
        panic!(
            "waiting for {what} ({js}), the page {outcome}; it shows {}; page errors: {:#?}",
            self.messages().await,
            self.errors()
        );
    }

    /// The messages the page shows where a refusal or a result appears.
    #[allow(dead_code)] // each browser-test binary uses a different subset of this helper
    async fn messages(&self) -> String {
        self.eval::<String>(
            "JSON.stringify(Object.fromEntries(['set-error', 'set-sig-result', 'sets-error']
               .map((id) => [id, (document.getElementById(id) || {}).textContent])))",
        )
        .await
    }

    /// Lays the page out in a window `width` CSS pixels wide and `height` high, as an operator's
    /// browser of that size does, instead of chromiumoxide's 800 by 600.
    #[allow(dead_code)] // each browser-test binary uses a different subset of this helper
    pub async fn resize(&self, width: i64, height: i64) {
        let params = SetDeviceMetricsOverrideParams::builder()
            .width(width)
            .height(height)
            .device_scale_factor(1.0)
            .mobile(false)
            .build()
            .expect("the window size");
        self.page
            .execute(params)
            .await
            .unwrap_or_else(|e| panic!("resize to {width}x{height}: {e}"));
    }

    /// Clicks the element `selector` names, as a pointer does.
    #[allow(dead_code)] // each browser-test binary uses a different subset of this helper
    pub async fn click(&self, selector: &str) {
        self.page
            .find_element(selector)
            .await
            .unwrap_or_else(|e| panic!("find {selector}: {e}"))
            .click()
            .await
            .unwrap_or_else(|e| panic!("click {selector}: {e}"));
    }

    /// Chooses `file` in the file input `selector` names, as an operator does in its dialog.
    #[allow(dead_code)] // each browser-test binary uses a different subset of this helper
    pub async fn choose_file(&self, selector: &str, file: &Path) {
        let input = self
            .page
            .find_element(selector)
            .await
            .unwrap_or_else(|e| panic!("find {selector}: {e}"));
        self.page
            .execute(
                SetFileInputFilesParams::builder()
                    .file(file.display().to_string())
                    .backend_node_id(input.backend_node_id)
                    .build()
                    .expect("the files"),
            )
            .await
            .unwrap_or_else(|e| panic!("choose {} in {selector}: {e}", file.display()));
    }

    /// Clicks `selector` and answers the bytes of the download the click starts, waiting for the
    /// browser's event that the download completed, under [`BOUND`].
    #[allow(dead_code)] // each browser-test binary uses a different subset of this helper
    pub async fn download(&mut self, selector: &str) -> Vec<u8> {
        self.click(selector).await;
        let downloads = &mut self.downloads;
        let completed = async {
            while let Some(progress) = downloads.next().await {
                match progress.state {
                    DownloadProgressState::Completed => return progress.file_path.clone(),
                    DownloadProgressState::Canceled => panic!("the download was cancelled"),
                    DownloadProgressState::InProgress => {}
                }
            }
            panic!("the browser closed before the download completed")
        };
        let Ok(path) = tokio::time::timeout(BOUND, completed).await else {
            panic!(
                "the download of {selector} did not complete within {BOUND:?}; page errors: {:#?}",
                self.errors()
            );
        };
        let path = PathBuf::from(path.expect("Chromium names the file it downloaded"));
        std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
    }

    /// Fails when the page recorded an error of §18, naming each, and closes the browser.
    pub async fn finish(mut self) {
        // A round trip to the page, so each event sent before its answer has arrived.
        let _: bool = self.eval("true").await;
        // Taken out of the recorder, so the drop of a failing test does not name them twice.
        let errors = {
            let mut recorder = self
                .recorder
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            recorder.drain();
            std::mem::take(&mut recorder.errors)
        };
        assert!(errors.is_empty(), "the page recorded errors: {errors:#?}");
        self.browser.close().await.expect("close the browser");
        self.browser.wait().await.expect("the browser exits");
        self.handler.abort();
    }
}

impl Drop for Ui {
    /// A test that fails for another reason names the errors the page recorded too (§18).
    fn drop(&mut self) {
        if std::thread::panicking() {
            let errors = self.errors();
            if !errors.is_empty() {
                eprintln!("the page recorded errors: {errors:#?}");
            }
        }
        self.handler.abort();
    }
}
