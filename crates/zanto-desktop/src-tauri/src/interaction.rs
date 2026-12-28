//! Questions to the user, shown by the window: one at a time in each chat, first in first out.
//!
//! Events: `ask {id, chatId, turnId, waiting, kind, …}` with the fields of `Ask`, and
//! `ask_closed {id}`.

use serde_json::{json, Value};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use tokio::sync::oneshot;
use zanto_core::ask::{Answer, Ask, Field, FieldKind, Interactor};
use zanto_core::chat::{Cancel, Turn};
use zanto_core::permissions::Access;

type SendEvent = Box<dyn Fn(&str, Value) + Send + Sync>;

/// One queue for the whole program: `Arc<Questions>` in the state of the app.
pub struct Questions {
    /// Sends an event to the window.
    send: SendEvent,
    queue: Mutex<Queue>,
}

#[derive(Default)]
struct Queue {
    all: Vec<Question>,
    /// zanto is closing: the answer to everything is no.
    closed: bool,
}

struct Question {
    id: String,
    ask: Ask,
    /// The chat, the turn, and whether that was stopped. None: the window caused it, and it is
    /// shown at once.
    from: Option<(String, String, Cancel)>,
    shown: bool,
    answer: oneshot::Sender<Answer>,
}

impl Question {
    fn chat(&self) -> Option<&str> {
        self.from.as_ref().map(|(chat, ..)| chat.as_str())
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("questions")
        .setup(|app, _| {
            let window = app.clone();
            app.manage(Arc::new(Questions::new(move |name, data| {
                if let Err(e) = window.emit(name, data) {
                    eprintln!("the window was not told about a question: {e}");
                }
            })));
            Ok(())
        })
        .build()
}

impl Questions {
    fn new(send: impl Fn(&str, Value) + Send + Sync + 'static) -> Self {
        Questions {
            send: Box::new(send),
            queue: Mutex::default(),
        }
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Show what can be shown now. Events are sent while the queue is held, so that they reach
    /// the window in the right order.
    fn show_next(&self, queue: &mut Queue) {
        for i in 0..queue.all.len() {
            let q = &queue.all[i];
            let stopped = q.from.as_ref().is_some_and(|(.., cancel)| cancel.stopped());
            let mut others = queue.all.iter().filter(|o| o.chat() == q.chat());
            let busy = q.from.is_some() && others.any(|o| o.shown);
            if q.shown || stopped || busy {
                continue;
            }
            let waiting = queue.all[i + 1..].iter();
            let waiting = waiting
                .filter(|o| o.from.is_some() && o.chat() == q.chat())
                .count();
            let mut event = json!(q.ask);
            event["id"] = json!(q.id);
            event["chatId"] = json!(q.chat());
            event["turnId"] = json!(q.from.as_ref().map(|(_, turn, _)| turn));
            event["waiting"] = json!(waiting);
            queue.all[i].shown = true;
            (self.send)("ask", event);
        }
    }

    /// Take a question out, and show the one after it.
    fn close(&self, queue: &mut Queue, id: &str) -> Option<Question> {
        let at = queue.all.iter().position(|q| q.id == id)?;
        let question = queue.all.remove(at);
        if question.shown {
            (self.send)("ask_closed", json!({ "id": id }));
        }
        self.show_next(queue);
        Some(question)
    }

    /// An answer of the window. One that doesn't fit leaves the question open.
    fn answer(&self, id: &str, value: Value) -> Result<(), String> {
        let mut queue = self.queue();
        let open = queue.all.iter().find(|q| q.id == id && q.shown);
        let open = open.ok_or("This question is closed.")?;
        let answer = fitting(&open.ask, value)?;
        if let Some(question) = self.close(&mut queue, id) {
            let _ = question.answer.send(answer);
        }
        Ok(())
    }

    fn close_all(&self) {
        let mut queue = self.queue();
        queue.closed = true;
        // Whoever waits gets a "no", because nobody can answer any more.
        for question in std::mem::take(&mut queue.all) {
            if question.shown {
                (self.send)("ask_closed", json!({ "id": question.id }));
            }
        }
    }
}

/// Takes the question out when nobody waits for the answer any more: it was stopped, or the
/// whole answer was given up.
struct Waiting<'a>(&'a Questions, String);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let mut queue = self.0.queue();
        self.0.close(&mut queue, &self.1);
    }
}

#[async_trait::async_trait]
impl Interactor for Questions {
    async fn ask(&self, from: Option<&Turn>, ask: Ask) -> Answer {
        let id = uuid::Uuid::new_v4().to_string();
        let (answer, answered) = oneshot::channel();
        let _waiting = {
            let mut queue = self.queue();
            if queue.closed || from.is_some_and(|t| t.cancel.stopped()) {
                return Answer::No;
            }
            queue.all.push(Question {
                id: id.clone(),
                ask,
                from: from.map(|t| (t.chat_id.clone(), t.turn_id.clone(), t.cancel.clone())),
                shown: false,
                answer,
            });
            self.show_next(&mut queue);
            Waiting(self, id)
        };
        let stopped = async {
            match from {
                Some(turn) => turn.cancel.wait().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            () = stopped => Answer::No,
            answer = answered => answer.unwrap_or(Answer::No),
        }
    }
}

/// What the window sent, if it is one of the choices of this question.
fn fitting(ask: &Ask, value: Value) -> Result<Answer, String> {
    let wrong = || "This answer doesn't fit the question.".to_string();
    if let Ask::Form { fields, .. } = ask {
        return match value {
            Value::Null => Ok(Answer::No),
            // "Skip".
            Value::String(no) if no == "no" => Ok(Answer::No),
            Value::Object(given) if given.keys().all(|k| fields.iter().any(|f| f.name == *k)) => {
                for field in fields {
                    check_field(field, given.get(&field.name).unwrap_or(&Value::Null))?;
                }
                Ok(Answer::Form(Value::Object(given)))
            }
            _ => Err(wrong()),
        };
    }
    match (value.as_str().ok_or_else(wrong)?, ask) {
        ("no", _) => Ok(Answer::No),
        ("once", Ask::File { .. }) => Ok(Answer::Once),
        ("chat", Ask::Site { .. }) => Ok(Answer::Chat),
        ("chat", Ask::File { access, .. }) if *access == Access::Read => Ok(Answer::Chat),
        ("always", Ask::Site { .. }) => Ok(Answer::Always),
        ("always", Ask::File { can_always, .. }) if *can_always => Ok(Answer::Always),
        ("run", Ask::Command { .. }) => Ok(Answer::Run),
        ("yes", Ask::Confirm { .. }) => Ok(Answer::Yes),
        _ => Err(wrong()),
    }
}

fn check_field(field: &Field, value: &Value) -> Result<(), String> {
    let empty = match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        _ => false,
    };
    if empty {
        return match field.required {
            true => Err(format!("Fill in \"{}\".", field.label)),
            false => Ok(()),
        };
    }
    let fits = match (field.kind, value) {
        (FieldKind::Choice, Value::String(text)) => field.options.contains(text),
        (FieldKind::Number, Value::String(_) | Value::Number(_)) => true,
        (_, Value::String(_)) => true,
        _ => false,
    };
    match fits {
        true => Ok(()),
        false => Err(format!("The answer to \"{}\" doesn't fit.", field.label)),
    }
}

/// `value`: `once`, `chat`, `always`, `run`, `yes`, `no`, or the fields of a form.
#[tauri::command(async)]
pub fn answer(
    questions: State<'_, Arc<Questions>>,
    id: String,
    value: Value,
) -> Result<(), String> {
    questions.answer(&id, value)
}

/// zanto is closing. Commands of the assistant that still run must end here.
pub fn on_exit<R: Runtime>(app: &AppHandle<R>) {
    app.state::<Arc<Questions>>().close_all();
    zanto_core::tools::end_all_commands();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use zanto_core::ask::FormPlace;
    use zanto_core::chat::Stop;
    use zanto_core::tools::testing;

    type Heard = Arc<Mutex<Vec<(String, Value)>>>;
    type Asked = tokio::task::JoinHandle<Answer>;

    fn questions() -> (Arc<Questions>, Heard) {
        let heard = Heard::default();
        let sent = heard.clone();
        let send = move |name: &str, data| sent.lock().unwrap().push((name.into(), data));
        (Arc::new(Questions::new(send)), heard)
    }

    fn turn(chat: &str, questions: &Arc<Questions>) -> (Arc<Turn>, Stop) {
        let (stop, cancel) = Cancel::new();
        let mut turn = testing::turn(chat, questions.clone());
        turn.cancel = cancel;
        (Arc::new(turn), stop)
    }

    fn confirm(text: &str) -> Ask {
        Ask::Confirm {
            text: text.into(),
            yes: "Yes".into(),
            no: "No".into(),
        }
    }

    /// Ask, and let it run until it waits.
    async fn ask(turn: Option<&Arc<Turn>>, all: &Arc<Questions>, ask: Ask) -> Asked {
        let (turn, all) = (turn.cloned(), all.clone());
        let task = tokio::spawn(async move { all.ask(turn.as_deref(), ask).await });
        settle().await;
        task
    }

    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }

    /// The texts of the questions shown so far, with how many waited.
    fn shown(heard: &Heard) -> Vec<(String, u64)> {
        let heard = heard.lock().unwrap();
        let asks = heard.iter().filter(|(name, _)| name == "ask");
        asks.map(|(_, a)| {
            let text = a["text"].as_str().unwrap().to_string();
            (text, a["waiting"].as_u64().unwrap())
        })
        .collect()
    }

    fn last_id(heard: &Heard) -> String {
        let heard = heard.lock().unwrap();
        let ask = heard.iter().rev().find(|(name, _)| name == "ask").unwrap();
        ask.1["id"].as_str().unwrap().into()
    }

    #[tokio::test]
    async fn questions_come_one_after_another_and_none_is_lost() {
        let (all, heard) = questions();
        let (one, _stop) = turn("1", &all);
        let mut asked = Vec::new();
        for text in ["a", "b", "c"] {
            asked.push(ask(Some(&one), &all, confirm(text)).await);
        }
        assert_eq!(shown(&heard), [("a".into(), 0)]);
        // Neither another chat nor the window waits for them.
        let (two, _stop) = turn("2", &all);
        let other = ask(Some(&two), &all, confirm("other")).await;
        let from_window = [
            ask(None, &all, confirm("w1")).await,
            ask(None, &all, confirm("w2")).await,
        ];
        let texts: Vec<String> = shown(&heard).into_iter().map(|s| s.0).collect();
        assert_eq!(texts, ["a", "other", "w1", "w2"]);
        let first = {
            let heard = heard.lock().unwrap();
            assert_eq!(heard[1].1["chatId"], "2");
            assert_eq!(heard[1].1["turnId"], json!(two.turn_id));
            assert_eq!(heard[2].1["chatId"], Value::Null);
            assert_eq!(heard[2].1["kind"], "confirm");
            heard[0].1["id"].as_str().unwrap().to_string()
        };
        all.answer(&first, json!("yes")).unwrap();
        assert_eq!(shown(&heard).last().unwrap(), &("b".into(), 1));
        // Twice, as with a double click: the next question isn't answered by it.
        assert!(all.answer(&first, json!("yes")).is_err());
        all.answer(&last_id(&heard), json!("no")).unwrap();
        all.answer(&last_id(&heard), json!("yes")).unwrap();
        let mut answers = Vec::new();
        for one in asked {
            answers.push(one.await.unwrap());
        }
        assert_eq!(answers, [Answer::Yes, Answer::No, Answer::Yes]);
        // Closing answers the rest.
        all.close_all();
        assert_eq!(other.await.unwrap(), Answer::No);
        for one in from_window {
            assert_eq!(one.await.unwrap(), Answer::No);
        }
        assert_eq!(all.ask(Some(&two), confirm("late")).await, Answer::No);
        let heard = heard.lock().unwrap();
        let count = |n: &str| heard.iter().filter(|(name, _)| name == n).count();
        assert_eq!((count("ask"), count("ask_closed")), (6, 6));
        assert!(all.queue().all.is_empty());
    }

    #[tokio::test]
    async fn stop_closes_all_questions_of_its_turn_and_none_comes_later() {
        let (all, heard) = questions();
        let (one, stop) = turn("1", &all);
        let (next, _stop) = turn("1", &all);
        let mut asked = Vec::new();
        for text in ["a", "b", "c"] {
            asked.push(ask(Some(&one), &all, confirm(text)).await);
        }
        let later = ask(Some(&next), &all, confirm("next turn")).await;
        stop.stop();
        for one in asked {
            let answer = tokio::time::timeout(Duration::from_secs(1), one).await;
            assert_eq!(answer.unwrap().unwrap(), Answer::No);
        }
        assert_eq!(all.ask(Some(&one), confirm("d")).await, Answer::No);
        settle().await;
        let texts: Vec<String> = shown(&heard).into_iter().map(|s| s.0).collect();
        assert_eq!(texts, ["a", "next turn"]);
        assert_eq!(heard.lock().unwrap()[1].0, "ask_closed");
        // Given up without Stop: the question doesn't stay.
        later.abort();
        let _ = later.await;
        assert_eq!(heard.lock().unwrap().last().unwrap().0, "ask_closed");
        assert!(all.queue().all.is_empty());
    }

    #[test]
    fn only_an_offered_choice_is_an_answer() {
        let file = |access, can_always| Ask::File {
            tool: "t".into(),
            access,
            path: "/a".into(),
            folder: "/".into(),
            can_always,
            preview: None,
        };
        let site = Ask::Site {
            url: "u".into(),
            host: "h".into(),
        };
        let command = Ask::Command {
            command: "ls".into(),
            folder: "/".into(),
        };
        let words = ["once", "chat", "always", "run", "yes", "no", "ONCE", ""];
        for (ask, good) in [
            (
                file(Access::Read, true),
                &["once", "chat", "always", "no"][..],
            ),
            (file(Access::Read, false), &["once", "chat", "no"]),
            (file(Access::Change, false), &["once", "no"]),
            (site, &["chat", "always", "no"]),
            (command, &["run", "no"]),
            (confirm("?"), &["yes", "no"]),
        ] {
            for word in words {
                let fits = fitting(&ask, json!(word)).is_ok();
                assert_eq!(fits, good.contains(&word), "{ask:?} {word}");
            }
            for other in [json!(null), json!({}), json!(true), json!(["yes"])] {
                assert!(fitting(&ask, other).is_err());
            }
        }
    }

    #[test]
    fn a_form_is_checked() {
        let field = |name: &str, kind, required| Field {
            name: name.into(),
            label: name.to_uppercase(),
            kind,
            required,
            options: vec!["x".into(), "y".into()],
            value: None,
        };
        let form = Ask::Form {
            title: "?".into(),
            fields: vec![
                field("a", FieldKind::Text, true),
                field("b", FieldKind::Choice, false),
                field("c", FieldKind::Number, false),
            ],
            place: FormPlace::Inline,
        };
        assert_eq!(fitting(&form, Value::Null), Ok(Answer::No));
        assert_eq!(fitting(&form, json!("no")), Ok(Answer::No));
        let good = json!({"a": "Tea", "b": null, "c": 5});
        assert_eq!(fitting(&form, good.clone()), Ok(Answer::Form(good)));
        for bad in [
            json!({}),
            json!({"a": " "}),
            json!({"a": "Tea", "b": "z"}),
            json!({"a": "Tea", "other": "x"}),
            json!({"a": {"b": "c"}}),
            json!({"a": "Tea", "c": [1]}),
            json!("yes"),
        ] {
            assert!(fitting(&form, bad.clone()).is_err(), "{bad}");
        }
    }
}
