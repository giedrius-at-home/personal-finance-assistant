//! Move → Gym: log a session by answering three fixed questions in your own
//! words (the server has Mistral turn "what did you do" into exercises and
//! sets), or one exercise by hand (any name, any number of sets, each with
//! its own repetitions and weight or help); see the day's workout, earlier
//! ones, and how one exercise has gone over time.

use std::sync::Arc;

use leptos::prelude::*;
use move_types::{
    Exercise, ExerciseDay, KnownExercise, Load, SESSION_KINDS, SessionAnswers, Set as LiftSet,
    Workout, number, sets_text,
};
use serde_json::json;

use super::today::Unavailable;
use super::{Refusal, day_label, send, state};
use crate::api::load;
use crate::ds::charts::{Line, LineChart, Series};
use crate::ds::patterns::{ACTIONS, CHIPS, FIELD_ROW, HINT, MUTED, SECTION_GRID};
use crate::ds::{
    Button, CONTROL, Card, CardDescription, CardHeader, CardTitle, Field, Heading, Icon, Input,
    Lucide, Select, Size, Skeleton, StepState, Variant, step_class,
};

/// One set being typed: (key, repetitions, kilograms).
type Row = (u32, RwSignal<String>, RwSignal<String>);

#[derive(Clone, Copy)]
struct Form {
    date: RwSignal<String>,
    /// The exercise being changed; empty while adding a new one.
    id: RwSignal<String>,
    name: RwSignal<String>,
    load: RwSignal<String>,
    note: RwSignal<String>,
    rows: RwSignal<Vec<Row>>,
    next: StoredValue<u32>,
    error: RwSignal<Option<String>>,
}

impl Form {
    fn new(date: String) -> Self {
        let form = Self {
            date: RwSignal::new(date),
            id: RwSignal::new(String::new()),
            name: RwSignal::new(String::new()),
            load: RwSignal::new(Load::Weight.id().to_owned()),
            note: RwSignal::new(String::new()),
            rows: RwSignal::new(Vec::new()),
            next: StoredValue::new(0),
            error: RwSignal::new(None),
        };
        form.set_rows(&[]);
        form
    }

    fn row(&self, reps: &str, kg: &str) -> Row {
        let key = self.next.get_value();
        self.next.set_value(key + 1);
        (
            key,
            RwSignal::new(reps.to_owned()),
            RwSignal::new(kg.to_owned()),
        )
    }

    /// The rows for `sets`; one empty row for none.
    fn set_rows(&self, sets: &[LiftSet]) {
        let rows = if sets.is_empty() {
            vec![self.row("", "")]
        } else {
            sets.iter()
                .map(|s| self.row(&s.reps.to_string(), &number(s.kg)))
                .collect()
        };
        self.rows.set(rows);
    }

    /// Another set like the last one.
    fn add_row(&self) {
        let last = self.rows.with_untracked(|r| {
            r.last()
                .map(|(_, reps, kg)| (reps.get_untracked(), kg.get_untracked()))
        });
        let (reps, kg) = last.unwrap_or_default();
        let row = self.row(&reps, &kg);
        self.rows.update(|r| r.push(row));
    }

    fn fill(&self, exercise: &Exercise) {
        self.id.set(exercise.id.clone());
        self.name.set(exercise.name.clone());
        self.load.set(exercise.load.id().to_owned());
        self.note.set(exercise.note.clone());
        self.set_rows(&exercise.sets);
        self.error.set(None);
    }

    fn clear(&self) {
        self.fill(&Exercise::default());
    }

    /// What the form holds, or why it cannot be saved.
    fn exercise(&self) -> Result<Exercise, String> {
        let load = Load::from_id(&self.load.get_untracked()).unwrap_or_default();
        let mut sets = Vec::new();
        for (i, (_, reps, kg)) in self.rows.get_untracked().iter().enumerate() {
            let reps_text = reps.get_untracked();
            if reps_text.trim().is_empty() && kg.get_untracked().trim().is_empty() {
                continue;
            }
            let reps = reps_text
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| {
                    format!("Set {}: enter the repetitions as a whole number.", i + 1)
                })?;
            let kg = match load {
                Load::Body => 0.0,
                _ => super::number(&kg.get_untracked())?.unwrap_or(0.0),
            };
            sets.push(LiftSet { reps, kg });
        }
        Ok(Exercise {
            id: self.id.get_untracked(),
            name: self.name.get_untracked(),
            load,
            sets,
            note: self.note.get_untracked(),
        })
    }
}

fn load_options() -> Vec<(String, String)> {
    Load::ALL
        .into_iter()
        .map(|l| (l.id().to_owned(), l.label().to_owned()))
        .collect()
}

#[component]
fn ExerciseForm(form: Form, known: Signal<Vec<KnownExercise>>) -> impl IntoView {
    let saving = RwSignal::new(false);
    // Picking an exercise done before brings back what was done last time.
    let recall = move |name: &str| {
        if !form.id.get_untracked().is_empty() {
            return;
        }
        let found = known.with_untracked(|k| {
            k.iter()
                .find(|k| k.name.eq_ignore_ascii_case(name.trim()))
                .cloned()
        });
        if let Some(k) = found {
            form.load.set(k.load.id().to_owned());
            form.set_rows(&k.last_sets);
        }
    };
    let save = move |_| {
        let exercise = match form.exercise() {
            Ok(e) => e,
            Err(why) => return form.error.set(Some(why)),
        };
        saving.set(true);
        let draft = json!({ "draft": { "date": form.date.get_untracked(), "exercise": exercise } });
        send::<Workout>("move_save_exercise", draft, form.error, move |_| {
            form.clear()
        });
        saving.set(false);
    };
    let body_weight = move || form.load.get() == Load::Body.id();
    view! {
        <div class="grid gap-4">
            <div class=FIELD_ROW>
                <Field label="Day" id="gym-date" class="basis-40">
                    <Input value=form.date id="gym-date" kind="date" />
                </Field>
                <Field label="Exercise" id="gym-name" class="min-w-0 flex-1 basis-56">
                    <input
                        id="gym-name"
                        class=CONTROL
                        list="gym-known"
                        placeholder="Pull ups"
                        autocomplete="off"
                        prop:value=move || form.name.get()
                        on:input=move |e| form.name.set(event_target_value(&e))
                        on:change=move |e| recall(&event_target_value(&e))
                    />
                    <datalist id="gym-known">
                        {move || known.get().into_iter().map(|k| view! { <option value=k.name></option> }).collect_view()}
                    </datalist>
                </Field>
                <Field label="Counted as" id="gym-load" class="basis-40" hint="\"kg help\" is for assisted machines and bands: less help is the better day.">
                    <Select value=form.load options=Signal::derive(load_options) id="gym-load" />
                </Field>
            </div>
            <div class="grid gap-2">
                <span class="text-sm font-medium">"Sets"</span>
                <For
                    each={move || form.rows.get().into_iter().enumerate().collect::<Vec<_>>()}
                    key=|(i, (key, _, _))| (*i, *key)
                    children=move |(i, (key, reps, kg))| view! {
                        <div class="flex items-center gap-2">
                            <span class="w-6 shrink-0 text-xs tabular-nums text-fg-muted">{i + 1}</span>
                            <Input value=reps kind="number" min="1" placeholder="Reps" label=format!("Set {} repetitions", i + 1) class="w-24" />
                            <span class="text-fg-muted">"×"</span>
                            <Input
                                value=kg
                                kind="number"
                                step="0.5"
                                min="0"
                                placeholder="kg"
                                label=format!("Set {} kilograms", i + 1)
                                class="w-24"
                                disabled=Signal::derive(body_weight)
                            />
                            <span class="text-xs text-fg-muted">{move || if body_weight() { "" } else { "kg" }}</span>
                            <Button
                                variant=Variant::Ghost
                                size=Size::IconSm
                                label=format!("Remove set {}", i + 1)
                                disabled=Signal::derive(move || form.rows.with(Vec::len) < 2)
                                on_click=Callback::new(move |_| form.rows.update(|r| r.retain(|(k, _, _)| *k != key)))
                            >
                                <Lucide icon=Icon::X size=14 />
                            </Button>
                        </div>
                    }
                />
                <div class=ACTIONS>
                    <Button variant=Variant::Secondary size=Size::Sm on_click=Callback::new(move |_| form.add_row())>
                        <Lucide icon=Icon::Plus size=14 />
                        "Same set again"
                    </Button>
                    <span class=HINT>"Each set can have its own repetitions and weight."</span>
                </div>
            </div>
            <Field label="Note" id="gym-note">
                <Input value=form.note id="gym-note" placeholder="Optional: grip, tempo, how it felt" />
            </Field>
            <div class=ACTIONS>
                <Button on_click=Callback::new(save) disabled=Signal::derive(move || saving.get())>
                    {move || if form.id.get().is_empty() { "Add to the workout" } else { "Save changes" }}
                </Button>
                {move || (!form.id.get().is_empty()).then(|| view! {
                    <Button variant=Variant::Ghost on_click=Callback::new(move |_| form.clear())>"Cancel"</Button>
                })}
            </div>
            <Refusal error=form.error />
        </div>
    }
}

/// [`CONTROL`] for a few lines of text.
const TEXT_AREA: &str = "min-h-24 w-full rounded-sm border border-border bg-card-strong px-3 py-2 text-sm text-fg placeholder:text-fg-muted focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring disabled:cursor-not-allowed disabled:opacity-50";

/// A workout the way the owner would say it: "Pull ups 3 × 8 @ 40 kg help, …".
fn said(workout: &Workout) -> String {
    workout
        .exercises
        .iter()
        .map(|e| format!("{} {}", e.name, sets_text(e.load, &e.sets)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The session as three questions, always the same: what kind, what was
/// done, how it went. The answers are free text; the server reads them.
#[component]
fn SessionForm(date: RwSignal<String>, workouts: Signal<Vec<Workout>>) -> impl IntoView {
    let kind = RwSignal::new(String::new());
    let did = RwSignal::new(String::new());
    let went = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let (busy, logged) = (RwSignal::new(false), RwSignal::new(false));
    // Reading ends with the workouts loaded anew or a refusal.
    Effect::new(move |_| {
        workouts.track();
        error.track();
        busy.set(false);
    });
    // The kinds offered, then the owner's own session names.
    let kinds = Memo::new(move |_| {
        let mut kinds: Vec<String> = SESSION_KINDS.iter().map(|k| (*k).to_owned()).collect();
        workouts.with(|all| {
            for w in all {
                let title = w.title.trim();
                if !title.is_empty()
                    && kinds.len() < SESSION_KINDS.len() + 6
                    && !kinds.iter().any(|k| k.eq_ignore_ascii_case(title))
                {
                    kinds.push(title.to_owned());
                }
            }
        });
        kinds
    });
    // The last session of the chosen kind, to go by.
    let last = Memo::new(move |_| {
        let (kind, date) = (kind.get(), date.get());
        if kind.is_empty() {
            return None;
        }
        workouts.with(|all| {
            all.iter()
                .find(|w| {
                    w.title.trim().eq_ignore_ascii_case(&kind)
                        && w.date != date
                        && !w.exercises.is_empty()
                })
                .map(|w| (day_label(&w.date), said(w)))
        })
    });
    let log = move |_| {
        let answers = SessionAnswers {
            date: date.get_untracked(),
            kind: kind.get_untracked(),
            did: did.get_untracked(),
            went: went.get_untracked(),
        };
        if answers.did.trim().is_empty() && answers.went.trim().is_empty() {
            return error.set(Some("Say what you did.".to_owned()));
        }
        busy.set(true);
        logged.set(false);
        send::<Workout>(
            "move_log_session",
            json!({ "answers": answers }),
            error,
            move |_| {
                kind.set(String::new());
                did.set(String::new());
                went.set(String::new());
                logged.set(true);
            },
        );
    };
    view! {
        <div class="grid gap-5">
            <Field label="Day" id="session-date" class="max-w-44">
                <Input value=date id="session-date" kind="date" />
            </Field>
            <div class="grid gap-1.5">
                <span class="text-sm font-medium">"1. What kind of session?"</span>
                <div class=CHIPS role="group" aria-label="Kind of session">
                    {move || kinds.get().into_iter().map(|name| {
                        let (shown, picked) = (name.clone(), name.clone());
                        let on = move || kind.with(|k| *k == name);
                        view! {
                            <button
                                type="button"
                                aria-pressed={let on = on.clone(); move || on().to_string()}
                                class={let on = on.clone(); move || step_class(if on() { StepState::Current } else { StepState::Upcoming })}
                                on:click=move |_| kind.update(|k| {
                                    *k = if *k == picked { String::new() } else { picked.clone() };
                                })
                            >
                                {shown}
                            </button>
                        }
                    }).collect_view()}
                </div>
            </div>
            <Field label="2. What did you do?" id="session-did" hint="Say it as you would to a friend: the exercises, the sets and repetitions, the weight. \"With 40 kg help\" for assisted machines and bands.">
                <textarea
                    id="session-did"
                    class=TEXT_AREA
                    rows="4"
                    maxlength="2000"
                    placeholder="Pull ups 3x8 with 40 kg help, lat pulldown 55 kg 10, 10, 8, curls 3x12 at 12.5, 10 min on the bike"
                    prop:value=move || did.get()
                    on:input=move |e| did.set(event_target_value(&e))
                ></textarea>
            </Field>
            {move || last.get().map(|(day, text)| {
                let again = text.clone();
                view! {
                    <div class="grid gap-2">
                        <p class=HINT><span class="font-medium text-fg">{format!("Last time ({day}): ")}</span>{text}</p>
                        <div>
                            <Button variant=Variant::Secondary size=Size::Sm on_click=Callback::new(move |_| did.set(again.clone()))>
                                "Start from last time"
                            </Button>
                        </div>
                    </div>
                }
            })}
            <Field label="3. How did it go?" id="session-went">
                <Input value=went id="session-went" placeholder="Optional: strong, tired, shoulder felt off" />
            </Field>
            <div class=ACTIONS>
                <Button on_click=Callback::new(log) disabled=busy>
                    {move || if busy.get() { "Reading…" } else { "Log the session" }}
                </Button>
                {move || logged.get().then(|| view! {
                    <span class=HINT role="status">"Logged. It is in the workout below; change anything there."</span>
                })}
            </div>
            <Refusal error />
        </div>
    }
}

/// The exercises of one workout; with `form`, each can be changed or removed.
fn exercise_list(workout: &Workout, form: Option<Form>) -> impl IntoView + use<> {
    let error = RwSignal::new(None::<String>);
    let rows = workout
        .exercises
        .iter()
        .map(|e| {
            let (id, kept) = (e.id.clone(), StoredValue::new(e.clone()));
            view! {
                <li class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 border-t border-line py-2 text-sm first:border-t-0">
                    <span class="min-w-0">
                        <span class="font-medium">{e.name.clone()}</span>
                        {(!e.note.is_empty()).then(|| view! { <span class="ml-2 text-xs text-fg-muted">{e.note.clone()}</span> })}
                    </span>
                    <span class="flex items-center gap-1">
                        <span class="tabular-nums text-fg-muted">{sets_text(e.load, &e.sets)}</span>
                        {form.map(|form| view! {
                            <Button variant=Variant::Ghost size=Size::IconSm label=format!("Change {}", e.name)
                                on_click=Callback::new(move |_| form.fill(&kept.get_value()))>
                                <Lucide icon=Icon::Pencil size=14 />
                            </Button>
                            <Button variant=Variant::Ghost size=Size::IconSm label=format!("Remove {}", e.name)
                                on_click=Callback::new({
                                    let id = id.clone();
                                    move |_| send::<()>("move_delete_exercise", json!({ "id": id.clone() }), error, |()| {})
                                })>
                                <Lucide icon=Icon::Trash2 size=14 />
                            </Button>
                        })}
                    </span>
                </li>
            }
        })
        .collect_view();
    view! {
        <ul class="m-0 list-none p-0">{rows}</ul>
        <Refusal error />
    }
}

#[component]
fn Progress(known: Signal<Vec<KnownExercise>>) -> impl IntoView {
    let app = state();
    let picked = RwSignal::new(String::new());
    // The exercise done most often, until another is chosen.
    Effect::new(move |_| {
        if picked.get_untracked().is_empty()
            && let Some(first) = known.with(|k| k.first().map(|k| k.name.clone()))
        {
            picked.set(first);
        }
    });
    let history = load::<Vec<ExerciseDay>, _>("move_exercise_history", move || {
        app.revision.track();
        json!({ "name": picked.get() })
    });
    let options = Signal::derive(move || {
        known
            .get()
            .into_iter()
            .map(|k| (k.name.clone(), format!("{} ({}×)", k.name, k.times)))
            .collect::<Vec<_>>()
    });
    view! {
        <Card>
            <CardHeader>
                <div>
                    <CardTitle level=Heading::H2>"Progress"</CardTitle>
                    <CardDescription>"The best set of each day: the heaviest weight, or the least help."</CardDescription>
                </div>
                <div class="w-56 shrink-0"><Select value=picked options label="Exercise" /></div>
            </CardHeader>
            {move || match history.data.get() {
                Some(Ok(days)) if !days.is_empty() => {
                    let load = days.last().map(|d| d.load).unwrap_or_default();
                    let unit = match load {
                        Load::Weight => "kg",
                        Load::Assist => "kg help",
                        Load::Body => "reps",
                    };
                    let values = days
                        .iter()
                        .map(|d| Some(if load == Load::Body { f64::from(d.reps) } else { d.best_kg }))
                        .collect();
                    let categories = days.iter().map(|d| day_label(&d.date)).collect::<Vec<_>>();
                    let every = (categories.len() / 6).max(1);
                    view! {
                        <LineChart
                            categories
                            series=vec![Series::new(0, "best", unit, values).line(Line::Straight)]
                            format=Arc::new(move |v: f64| format!("{} {unit}", number(v)))
                            height=200
                            label_every=every
                            label="Best set by day".to_owned()
                        />
                        <ul class="m-0 mt-3 list-none p-0">
                            {days.iter().rev().take(8).map(|d| view! {
                                <li class="flex justify-between gap-3 border-t border-line py-1.5 text-sm first:border-t-0">
                                    <span class="text-fg-muted">{day_label(&d.date)}</span>
                                    <span class="tabular-nums">{sets_text(d.load, &d.sets)}</span>
                                </li>
                            }).collect_view()}
                        </ul>
                    }.into_any()
                }
                Some(Err(why)) => view! { <p class=MUTED>{why}</p> }.into_any(),
                _ => view! { <p class=MUTED>"Log an exercise and its progress shows here."</p> }.into_any(),
            }}
        </Card>
    }
}

#[component]
pub fn Gym() -> impl IntoView {
    let app = state();
    let form = Form::new(app.today.get_value());
    let workouts = load::<Vec<Workout>, _>("move_workouts", move || {
        app.revision.track();
        json!({})
    });
    let known_loaded = load::<Vec<KnownExercise>, _>("move_exercises", move || {
        app.revision.track();
        json!({})
    });
    let known = Signal::derive(move || {
        known_loaded
            .data
            .get()
            .and_then(Result::ok)
            .unwrap_or_default()
    });
    let of_day = Memo::new(move |_| {
        let date = form.date.get();
        workouts
            .data
            .get()
            .and_then(Result::ok)
            .and_then(|all| all.into_iter().find(|w| w.date == date))
    });
    let all = Signal::derive(move || workouts.data.get().and_then(Result::ok).unwrap_or_default());
    let (title, note) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    Effect::new(move |_| {
        let workout = of_day.get();
        title.set(
            workout
                .as_ref()
                .map(|w| w.title.clone())
                .unwrap_or_default(),
        );
        note.set(workout.map(|w| w.note).unwrap_or_default());
    });
    let about_error = RwSignal::new(None::<String>);
    let save_about = move |_| {
        let args = json!({ "date": form.date.get_untracked(), "title": title.get_untracked(), "note": note.get_untracked() });
        send::<Workout>("move_save_workout", args, about_error, |_| {});
    };
    view! {
        <div class=SECTION_GRID>
            {move || match workouts.data.get() {
                Some(Err(why)) => view! { <Unavailable why /> }.into_any(),
                None => view! { <Skeleton class="h-56 rounded-xl" /> }.into_any(),
                Some(Ok(_)) => ().into_any(),
            }}
            <Card>
                <CardHeader>
                    <div>
                        <CardTitle level=Heading::H2>"Log a session"</CardTitle>
                        <CardDescription>"Three questions, answered in your own words; the exercises and sets are read from what you say."</CardDescription>
                    </div>
                </CardHeader>
                <SessionForm date=form.date workouts=all />
            </Card>
            <Card>
                <CardHeader>
                    <div>
                        <CardTitle level=Heading::H2>{move || if form.id.get().is_empty() { "Or one exercise by hand" } else { "Change the exercise" }}</CardTitle>
                        <CardDescription>"Type any exercise; one done before fills in last time's sets."</CardDescription>
                    </div>
                </CardHeader>
                <ExerciseForm form known />
            </Card>
            <Card>
                <CardHeader>
                    <div>
                        <CardTitle level=Heading::H2>{move || format!("Workout of {}", day_label(&form.date.get()))}</CardTitle>
                        <CardDescription>
                            {move || match of_day.get() {
                                Some(w) => format!("{} exercises.", w.exercises.len()),
                                None => "Nothing logged on this day.".to_owned(),
                            }}
                        </CardDescription>
                    </div>
                </CardHeader>
                {move || of_day.get().map(|w| exercise_list(&w, Some(form)))}
                <div class=cn_about()>
                    <Field label="Name of the session" id="gym-title" class="min-w-0 flex-1 basis-48">
                        <Input value=title id="gym-title" placeholder="Pull day" />
                    </Field>
                    <Field label="How it went" id="gym-about" class="min-w-0 flex-[2] basis-64">
                        <Input value=note id="gym-about" placeholder="Optional" />
                    </Field>
                    <Button variant=Variant::Secondary on_click=Callback::new(save_about)>"Save"</Button>
                </div>
                <Refusal error=about_error />
            </Card>
            <Progress known />
            <Card>
                <CardHeader>
                    <CardTitle level=Heading::H2>"Earlier workouts"</CardTitle>
                </CardHeader>
                {move || {
                    let all = workouts.data.get().and_then(Result::ok).unwrap_or_default();
                    if all.is_empty() {
                        return view! { <p class=MUTED>"No workouts yet."</p> }.into_any();
                    }
                    all.into_iter().take(30).map(|w| {
                        let date = w.date.clone();
                        view! {
                            <details class="border-t border-line py-2 first:border-t-0">
                                <summary class="flex cursor-pointer items-baseline justify-between gap-3 text-sm">
                                    <span class="font-medium">
                                        {day_label(&w.date)}
                                        {(!w.title.is_empty()).then(|| format!(" · {}", w.title))}
                                    </span>
                                    <span class="text-xs text-fg-muted">{format!("{} exercises", w.exercises.len())}</span>
                                </summary>
                                <div class="mt-2 grid gap-2">
                                    {(!w.note.is_empty()).then(|| view! { <p class=HINT>{w.note.clone()}</p> })}
                                    {exercise_list(&w, None)}
                                    <div>
                                        <Button variant=Variant::Ghost size=Size::Sm on_click=Callback::new(move |_| {
                                            form.clear();
                                            form.date.set(date.clone());
                                        })>"Open this day"</Button>
                                    </div>
                                </div>
                            </details>
                        }
                    }).collect_view().into_any()
                }}
            </Card>
        </div>
    }
}

fn cn_about() -> &'static str {
    "mt-4 flex flex-wrap items-end gap-3 border-t border-line pt-4"
}
