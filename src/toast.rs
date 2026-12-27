//! Windows messages of the dispatch with buttons. Those a page raises itself can't have any.

use std::cell::RefCell;
use std::sync::mpsc;

use super::*;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};
use windows::core::{HSTRING, Interface};

/// Windows shows the name and icon registered under this ID as the sender.
const APP: &str = "EM4DispatchHub";

/// Tag of the message and ID of its button, empty for a click on the message itself.
pub type Click = (String, String);

pub struct Toasts {
    // One per window, so closing one leaves the messages of the others alone.
    group: HSTRING,
    // Windows drops the click handler together with the message.
    shown: RefCell<HashMap<String, ToastNotification>>,
    clicks: mpsc::Sender<Click>,
    ctx: egui::Context,
}

fn escape(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The tag and the message as Windows wants it.
fn xml(note: &Value) -> Option<(String, String)> {
    let text = |v: &Value, key: &str| v.get(key)?.as_str().map(escape);
    // Windows takes 64 characters.
    let tag = note.get("tag")?.as_str().filter(|t| !t.is_empty() && t.encode_utf16().count() <= 64)?;
    let (title, body) = (text(note, "title")?, text(note, "body")?);
    let buttons: String = note
        .get("actions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(5)
        .filter_map(|a| Some(format!(r#"<action activationType="background" arguments="{}" content="{}"/>"#, text(a, "id")?, text(a, "label")?)))
        .collect();
    let (long, actions) = if buttons.is_empty() { ("", buttons) } else { (r#" duration="long""#, format!("<actions>{buttons}</actions>")) };
    let xml = format!(r#"<toast{long}><visual><binding template="ToastGeneric"><text>{title}</text><text>{body}</text></binding></visual>{actions}</toast>"#);
    Some((tag.to_string(), xml))
}

fn register() -> std::io::Result<()> {
    let icon = window::data_dir().join("logo.png");
    if std::fs::metadata(&icon).map(|m| m.len()).ok() != Some(LOGO.len() as u64) {
        std::fs::create_dir_all(window::data_dir())?;
        std::fs::write(&icon, LOGO)?;
    }
    let (key, _) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(format!(r"Software\Classes\AppUserModelId\{APP}"))?;
    key.set_value("DisplayName", &"EM4 Dispatch Hub")?;
    key.set_value("IconUri", &icon.as_os_str())
}

impl Toasts {
    pub fn new(ctx: &egui::Context) -> (Self, mpsc::Receiver<Click>) {
        let (clicks, received) = mpsc::channel();
        let group = HSTRING::from(std::process::id().to_string());
        (Toasts { group, shown: RefCell::default(), clicks, ctx: ctx.clone() }, received)
    }

    /// Reads a page's message: `notify` shows one, `unnotify` takes one back.
    pub fn handle(&self, message: &Value) {
        if let Some((tag, xml)) = message.get("notify").and_then(xml)
            && let Err(e) = self.show(&tag, &xml)
        {
            log_error(&format!("Windows-Meldung: {e}"));
        }
        if let Some(tag) = message.get("unnotify").and_then(Value::as_str)
            && self.shown.borrow_mut().remove(tag).is_some()
            && let Ok(history) = ToastNotificationManager::History()
        {
            let _ = history.RemoveGroupedTagWithId(&tag.into(), &self.group, &APP.into());
        }
    }

    fn show(&self, tag: &str, xml: &str) -> Result<(), Box<dyn std::error::Error>> {
        register()?;
        let document = XmlDocument::new()?;
        document.LoadXml(&xml.into())?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        toast.SetTag(&tag.into())?;
        toast.SetGroup(&self.group)?;
        let (clicks, ctx, own) = (self.clicks.clone(), self.ctx.clone(), tag.to_string());
        toast.Activated(&TypedEventHandler::new(move |_, args: windows::core::Ref<windows::core::IInspectable>| {
            let action = args.ok()?.cast::<ToastActivatedEventArgs>()?.Arguments()?.to_string();
            // Windows calls from a thread of its own, the page belongs to the window's.
            let _ = clicks.send((own.clone(), action));
            ctx.request_repaint();
            Ok(())
        }))?;
        ToastNotificationManager::CreateToastNotifierWithId(&APP.into())?.Show(&toast)?;
        self.shown.borrow_mut().insert(tag.to_string(), toast);
        Ok(())
    }

    /// Nobody would answer the buttons once the page is gone.
    pub fn clear(&self) {
        if !self.shown.take().is_empty()
            && let Ok(history) = ToastNotificationManager::History()
        {
            let _ = history.RemoveGroupWithId(&self.group, &APP.into());
        }
    }
}

impl Drop for Toasts {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_page_sends_stays_text() {
        let read = |text: &str| xml(&serde_json::from_str(text).unwrap());
        let (tag, xml) = read(r#"{"tag":"speech-1","title":"Sprechwunsch","body":"<b>\"A\" & B\u0007","actions":[{"id":"call","label":"Sprechaufforderung"},{"id":7}]}"#).unwrap();
        assert_eq!(tag, "speech-1");
        assert!(xml.contains("<text>&lt;b&gt;&quot;A&quot; &amp; B</text>"), "{xml}");
        assert_eq!(xml.matches("<action ").count(), 1);
        XmlDocument::new().unwrap().LoadXml(&xml.as_str().into()).unwrap();
        assert!(!read(r#"{"tag":"a","title":"t","body":"b"}"#).unwrap().1.contains("actions"));
        assert!(read(r#"{"tag":"","title":"t","body":"b"}"#).is_none());
        assert!(read(&format!(r#"{{"tag":"{}","title":"t","body":"b"}}"#, "x".repeat(65))).is_none());
    }
}
