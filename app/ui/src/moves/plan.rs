//! Move → Plan & watch: how often the owner means to go, the food targets,
//! the gym reminder, and the watch's data from the phone's Health Connect
//! export.

use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use move_types::{ImportReport, Settings, Watch, number};
use serde_json::json;

use super::today::Unavailable;
use super::{Refusal, day_label, js, send, state};
use crate::api::{in_app, load};
use crate::ds::patterns::{ACTIONS, CHIPS, FIELD_ROW, HINT, MUTED, SECTION_GRID};
use crate::ds::{
    Button, CONTROL, Card, CardDescription, CardHeader, CardTitle, Field, Heading, Input, Skeleton,
    StepState, Switch, TABLE, TABLE_CONTAINER, TCELL, TCELL_NUM, TH, TH_NUM, TROW, step_class,
};

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

#[component]
fn PlanForm(settings: Settings) -> impl IntoView {
    let text = |value: Option<f64>| RwSignal::new(value.map(number).unwrap_or_default());
    let sessions = RwSignal::new(settings.sessions_per_week.to_string());
    let days = RwSignal::new(settings.gym_days.clone());
    let kcal = text(settings.kcal_target);
    let protein = text(settings.protein_target);
    let drinks = text(settings.drinks_limit);
    let reminder = RwSignal::new(settings.reminder);
    let after = RwSignal::new(settings.reminder_after_days.to_string());
    let hour = RwSignal::new(settings.reminder_hour.to_string());
    let zone = RwSignal::new(settings.timezone.clone());
    let model = RwSignal::new(settings.scan_model.clone());
    let error = RwSignal::new(None::<String>);
    let saved = RwSignal::new(false);
    let save = move |_| {
        saved.set(false);
        let whole = |s: RwSignal<String>, what: &str| {
            s.get_untracked()
                .trim()
                .parse::<u32>()
                .map_err(|_| format!("{what} must be a whole number."))
        };
        let built = (|| {
            Ok::<_, String>(Settings {
                timezone: zone.get_untracked(),
                sessions_per_week: whole(sessions, "Sessions a week")?,
                gym_days: days.get_untracked(),
                kcal_target: super::number(&kcal.get_untracked())?,
                protein_target: super::number(&protein.get_untracked())?,
                drinks_limit: super::number(&drinks.get_untracked())?,
                reminder: reminder.get_untracked(),
                reminder_after_days: whole(after, "The days off")?,
                reminder_hour: u8::try_from(whole(hour, "The hour")?).unwrap_or(u8::MAX),
                scan_model: model.get_untracked(),
            })
        })();
        match built {
            Ok(settings) => send::<Settings>(
                "move_save_settings",
                json!({ "settings": settings }),
                error,
                move |_| saved.set(true),
            ),
            Err(why) => error.set(Some(why)),
        }
    };
    view! {
        <div class="grid gap-5">
            <div class=FIELD_ROW>
                <Field label="Gym sessions a week" id="plan-sessions" class="basis-44">
                    <Input value=sessions id="plan-sessions" kind="number" min="1" max="14" />
                </Field>
                <div class="grid gap-1.5">
                    <span class="text-sm font-medium">"Planned days"</span>
                    <div class=CHIPS role="group" aria-label="Planned gym days">
                        {DAYS.iter().enumerate().map(|(i, name)| {
                            let day = i as u8 + 1;
                            let on = move || days.with(|d| d.contains(&day));
                            view! {
                                <button
                                    type="button"
                                    aria-pressed=move || on().to_string()
                                    class=move || step_class(if on() { StepState::Current } else { StepState::Upcoming })
                                    on:click=move |_| days.update(|d| {
                                        if d.contains(&day) { d.retain(|x| *x != day) } else { d.push(day) }
                                    })
                                >
                                    {*name}
                                </button>
                            }
                        }).collect_view()}
                    </div>
                </div>
            </div>
            <div class=FIELD_ROW>
                <Field label="Calories a day" id="plan-kcal" class="basis-40 flex-1">
                    <Input value=kcal id="plan-kcal" kind="number" min="0" placeholder="No target" />
                </Field>
                <Field label="Protein a day (g)" id="plan-protein" class="basis-40 flex-1">
                    <Input value=protein id="plan-protein" kind="number" min="0" placeholder="No target" />
                </Field>
                <Field label="Drinks a week, at most" id="plan-drinks" class="basis-40 flex-1" hint="Standard drinks of alcohol; one is about 10 g of alcohol.">
                    <Input value=drinks id="plan-drinks" kind="number" min="0" placeholder="No limit" />
                </Field>
            </div>
            <div class="grid gap-3 border-t border-line pt-5">
                <label class="flex items-center gap-3 text-sm font-medium">
                    <Switch checked=reminder.into() on_change=Callback::new(move |on| reminder.set(on)) label="Gym reminder" />
                    "Ask me if I want to go to the gym"
                </label>
                <div class=FIELD_ROW>
                    <Field label="After days off" id="plan-after" class="basis-36">
                        <Input value=after id="plan-after" kind="number" min="1" max="60" />
                    </Field>
                    <Field label="At hour (0–23)" id="plan-hour" class="basis-36">
                        <Input value=hour id="plan-hour" kind="number" min="0" max="23" />
                    </Field>
                    <Field label="Time zone" id="plan-zone" class="min-w-0 flex-1 basis-48">
                        <Input value=zone id="plan-zone" />
                    </Field>
                </div>
                <p class=HINT>
                    "At most one a day, also on a planned day you have not been yet. It arrives on every phone with notifications on: Money → Manage → Settings → Phone notifications."
                </p>
            </div>
            <div class="grid gap-3 border-t border-line pt-5">
                <Field label="Model that reads scan sheets" id="plan-model" class="max-w-sm" hint="A Mistral model that can read pictures. The key is the one saved in Money → Manage → Settings → AI.">
                    <Input value=model id="plan-model" />
                </Field>
            </div>
            <div class=ACTIONS>
                <Button on_click=Callback::new(save)>"Save the plan"</Button>
                {move || saved.get().then(|| view! { <span class=HINT role="status">"Saved."</span> })}
            </div>
            <Refusal error />
        </div>
    }
}

#[component]
fn WatchCard() -> impl IntoView {
    let app = state();
    let watch = load::<Watch, _>("move_watch", move || {
        app.revision.track();
        json!({})
    });
    let input = NodeRef::<html::Input>::new();
    let error = RwSignal::new(None::<String>);
    let report = RwSignal::new(None::<ImportReport>);
    let busy = RwSignal::new(false);
    let upload = move |_| {
        let Some(file) = input.get_untracked() else {
            return;
        };
        busy.set(true);
        report.set(None);
        spawn_local(async move {
            match js::upload_picked(&file, "/move/health-import").await {
                Ok(answer) => {
                    let read = answer
                        .as_string()
                        .and_then(|text| serde_json::from_str::<ImportReport>(&text).ok());
                    error.set(None);
                    report.set(read);
                    js::clear_input(&file);
                    app.revision.update(|n| *n += 1);
                }
                Err(why) => error.set(Some(js::reason(&why))),
            }
            busy.set(false);
        });
    };
    view! {
        <Card>
            <CardHeader>
                <div>
                    <CardTitle level=Heading::H2>"Watch data"</CardTitle>
                    <CardDescription>
                        "Samsung Health and Google Fit have no way in from a server, so the watch's data comes through the phone: Samsung Health syncs to Health Connect, and Health Connect exports a file."
                    </CardDescription>
                </div>
            </CardHeader>
            <div class="grid gap-4">
                <ol class="m-0 grid list-decimal gap-1 pl-5 text-sm text-fg-muted">
                    <li>"Samsung Health → Settings → Health Connect: allow it to share steps, sleep, heart rate, exercise and weight."</li>
                    <li>"Android Settings → Health Connect → Manage data → Export: export now, or on a schedule."</li>
                    <li>"Open Move in the phone's browser and upload the exported ZIP here. Uploading again only adds what is new."</li>
                </ol>
                {if in_app() {
                    view! { <p class=MUTED>"Upload from the phone's browser; the Mac app cannot send the file."</p> }.into_any()
                } else {
                    view! {
                        <div class=FIELD_ROW>
                            <Field label="Health Connect export (ZIP)" id="watch-file" class="min-w-0 flex-1 basis-56">
                                <input node_ref=input id="watch-file" type="file" accept=".zip,.db,application/zip" class=format!("{CONTROL} h-auto py-2") />
                            </Field>
                            <Button on_click=Callback::new(upload) disabled=Signal::derive(move || busy.get())>
                                {move || if busy.get() { "Reading the export…" } else { "Upload" }}
                            </Button>
                        </div>
                    }.into_any()
                }}
                <Refusal error />
                {move || report.get().map(|r| view! {
                    <p class="text-sm" role="status">
                        {format!("Read {} days, {} exercise sessions and {} weights ({}).", r.days, r.sessions, r.weights, r.read.join(", "))}
                        {(!r.missing.is_empty()).then(|| format!(" Not in this export: {}.", r.missing.join(", ")))}
                    </p>
                })}
                {move || match watch.data.get() {
                    None => view! { <Skeleton class="h-24 rounded-xl" /> }.into_any(),
                    Some(Err(why)) => view! { <p class=MUTED>{why}</p> }.into_any(),
                    Some(Ok(w)) if w.days.is_empty() && w.sessions.is_empty() => {
                        view! { <p class=MUTED>"No watch data yet."</p> }.into_any()
                    }
                    Some(Ok(w)) => {
                        let dash = || "–".to_owned();
                        view! {
                            {w.imported_at.map(|at| view! { <p class=HINT>{format!("Last upload {at}.")}</p> })}
                            <div class=TABLE_CONTAINER>
                                <table class=TABLE>
                                    <thead><tr>
                                        <th class=TH>"Day"</th>
                                        <th class=TH_NUM>"Steps"</th>
                                        <th class=TH_NUM>"Active kcal"</th>
                                        <th class=TH_NUM>"Sleep"</th>
                                        <th class=TH_NUM>"Resting pulse"</th>
                                    </tr></thead>
                                    <tbody>
                                        {w.days.into_iter().take(14).map(|d| view! {
                                            <tr class=TROW>
                                                <td class=TCELL>{day_label(&d.date)}</td>
                                                <td class=TCELL_NUM>{d.steps.map(|s| s.to_string()).unwrap_or_else(dash)}</td>
                                                <td class=TCELL_NUM>{d.active_kcal.map(number).unwrap_or_else(dash)}</td>
                                                <td class=TCELL_NUM>{d.sleep_minutes.map(|m| format!("{} h {:02}", m / 60, m % 60)).unwrap_or_else(dash)}</td>
                                                <td class=TCELL_NUM>{d.resting_hr.map(|h| h.to_string()).unwrap_or_else(dash)}</td>
                                            </tr>
                                        }).collect_view()}
                                    </tbody>
                                </table>
                            </div>
                            {(!w.sessions.is_empty()).then(|| view! {
                                <div class="grid gap-1">
                                    <span class="text-sm font-medium">"Sessions the watch recorded"</span>
                                    <ul class="m-0 list-none p-0">
                                        {w.sessions.into_iter().take(12).map(|s| view! {
                                            <li class="flex justify-between gap-3 border-t border-line py-1.5 text-sm first:border-t-0">
                                                <span>{s.kind}</span>
                                                <span class="tabular-nums text-fg-muted">{format!("{} · {} min", day_label(&s.date), s.minutes)}</span>
                                            </li>
                                        }).collect_view()}
                                    </ul>
                                </div>
                            })}
                        }.into_any()
                    }
                }}
            </div>
        </Card>
    }
}

#[component]
pub fn Plan() -> impl IntoView {
    // Read once: reloading after a save would put typed text back.
    let settings = load::<Settings, _>("move_settings", || json!({}));
    view! {
        <div class=SECTION_GRID>
            <Card>
                <CardHeader>
                    <div>
                        <CardTitle level=Heading::H2>"The plan"</CardTitle>
                        <CardDescription>"How often you mean to go, and what you aim to eat and drink."</CardDescription>
                    </div>
                </CardHeader>
                {move || match settings.data.get() {
                    None => view! { <Skeleton class="h-56 rounded-xl" /> }.into_any(),
                    Some(Err(why)) => view! { <Unavailable why /> }.into_any(),
                    Some(Ok(settings)) => view! { <PlanForm settings /> }.into_any(),
                }}
            </Card>
            <WatchCard />
        </div>
    }
}
