//! Move → Today: how long since the gym, the week against the plan, and
//! what was eaten and drunk today.

use std::sync::Arc;

use leptos::prelude::*;
use move_types::{Today as Report, number, sets_text};
use serde_json::json;

use super::{Tab, day_label, state};
use crate::api::load;
use crate::ds::charts::{BarChart, Series};
use crate::ds::patterns::{ACTIONS, MUTED, ROW_LIST, SECTION_GRID};
use crate::ds::{
    Button, Card, CardDescription, CardHeader, CardTitle, EmptyState, Heading, Icon, METRIC_STRIP,
    Metric, Size, Skeleton, Variant,
};

/// Shown when Move's commands do not answer: the Mac app on its own data
/// has no Move; it lives on the server.
#[component]
pub fn Unavailable(why: String) -> impl IntoView {
    view! {
        <EmptyState
            title="Move is not available here"
            icon=Icon::CircleAlert
            description=format!("Move's data lives on the server. {why}")
        />
    }
}

fn against(value: f64, target: Option<f64>, unit: &str) -> Vec<(String, String)> {
    match target {
        Some(target) if target > 0.0 => {
            let left = target - value;
            vec![
                ("Target".into(), format!("{} {unit}", number(target))),
                if left >= 0.0 {
                    ("Left".into(), format!("{} {unit}", number(left.round())))
                } else {
                    ("Over".into(), format!("{} {unit}", number(-left.round())))
                },
            ]
        }
        _ => Vec::new(),
    }
}

fn metrics(t: Report) -> impl IntoView + use<> {
    let off = match t.days_since_gym {
        None => "No workout yet".to_owned(),
        Some(0) => "Went today".to_owned(),
        Some(1) => "1 day".to_owned(),
        Some(n) => format!("{n} days"),
    };
    let mut off_facts = Vec::new();
    if let Some(last) = &t.last_gym {
        off_facts.push(("Last workout".to_owned(), day_label(last)));
    }
    if t.planned_today && t.workout.is_none() {
        off_facts.push(("Today".to_owned(), "Planned gym day".to_owned()));
    }
    let left = t.week_target.saturating_sub(t.week_sessions);
    let mut week_facts = vec![(
        "Still to go".to_owned(),
        if left == 0 {
            "Plan met".to_owned()
        } else {
            left.to_string()
        },
    )];
    if t.streak_weeks > 0 {
        week_facts.push((
            "Weeks on plan in a row".to_owned(),
            t.streak_weeks.to_string(),
        ));
    }
    let weight = t.weight.clone();
    let weight_facts = match (&t.weight, &t.weight_before) {
        (Some(now), Some(before)) => {
            let change = now.value - before.value;
            vec![
                ("Measured".to_owned(), day_label(&now.date)),
                (
                    format!("Since {}", day_label(&before.date)),
                    format!(
                        "{}{} kg",
                        if change > 0.0 { "+" } else { "" },
                        number(change)
                    ),
                ),
            ]
        }
        (Some(now), None) => vec![("Measured".to_owned(), day_label(&now.date))],
        _ => Vec::new(),
    };
    let drinks_facts = match t.drinks_limit {
        Some(limit) => vec![
            ("Today".to_owned(), number(t.food.drinks)),
            ("Weekly limit".to_owned(), number(limit)),
        ],
        None => vec![("Today".to_owned(), number(t.food.drinks))],
    };
    let watch = t.watch.clone();
    view! {
        <div class=METRIC_STRIP>
            <Metric label="Off the gym" facts=off_facts>{off}</Metric>
            <Metric label="This week" facts=week_facts>
                {format!("{} of {}", t.week_sessions, t.week_target)}
            </Metric>
            <Metric label="Calories today" facts=against(t.food.kcal, t.kcal_target, "kcal")>
                {format!("{} kcal", number(t.food.kcal.round()))}
            </Metric>
            <Metric label="Protein today" facts=against(t.food.protein, t.protein_target, "g")>
                {format!("{} g", number(t.food.protein.round()))}
            </Metric>
            <Metric label="Drinks this week" facts=drinks_facts>{number(t.drinks_week)}</Metric>
            {weight.map(|w| view! {
                <Metric label="Weight" facts=weight_facts>{format!("{} kg", number(w.value))}</Metric>
            })}
            {watch.and_then(|w| w.steps).map(|steps| view! {
                <Metric label="Steps today">{steps.to_string()}</Metric>
            })}
        </div>
    }
}

#[component]
pub fn Today() -> impl IntoView {
    let app = state();
    let report = load::<Report, _>("move_today", move || {
        app.revision.track();
        json!({ "date": app.today.get_value() })
    });
    move || match report.data.get() {
        None => view! { <Skeleton class="h-56 rounded-xl" /> }.into_any(),
        Some(Err(why)) => view! { <Unavailable why /> }.into_any(),
        Some(Ok(t)) => {
            let categories: Vec<String> = t
                .weeks
                .iter()
                .map(|w| {
                    day_label(&w.start)
                        .split_once(' ')
                        .map(|(_, d)| d.to_owned())
                        .unwrap_or_default()
                })
                .collect();
            let sessions = t
                .weeks
                .iter()
                .map(|w| Some(f64::from(w.sessions)))
                .collect();
            let target = f64::from(t.week_target);
            let plan = Series::new(1, "plan", "Plan", vec![Some(target); t.weeks.len()])
                .line(crate::ds::charts::Line::Dashed);
            let workout = t.workout.clone();
            let (logged, been) = (workout.is_some(), t.last_gym.is_some());
            view! {
                <div class=SECTION_GRID>
                    <Card>{metrics(t)}</Card>
                    <Card>
                        <CardHeader>
                            <div>
                                <CardTitle level=Heading::H2>"Today's workout"</CardTitle>
                                <CardDescription>
                                    {if logged { "Logged so far." } else { "Nothing logged today." }}
                                </CardDescription>
                            </div>
                            <div class=ACTIONS>
                                <Button size=Size::Sm on_click=Callback::new(move |_| app.tab.set(Tab::Gym))>"Log exercise"</Button>
                                <Button variant=Variant::Secondary size=Size::Sm on_click=Callback::new(move |_| app.tab.set(Tab::Food))>"Log food"</Button>
                            </div>
                        </CardHeader>
                        {workout.map(|w| view! {
                            <ul class=cn_list()>
                                {w.exercises.into_iter().map(|e| view! {
                                    <li class="flex items-baseline justify-between gap-3 border-t border-line py-2 text-sm first:border-t-0">
                                        <span class="font-medium">{e.name.clone()}</span>
                                        <span class="tabular-nums text-fg-muted">{sets_text(e.load, &e.sets)}</span>
                                    </li>
                                }).collect_view()}
                            </ul>
                        })}
                    </Card>
                    <Card>
                        <CardHeader>
                            <div>
                                <CardTitle level=Heading::H2>"Gym visits a week"</CardTitle>
                                <CardDescription>"The last 12 weeks against the plan; weeks start on Monday."</CardDescription>
                            </div>
                        </CardHeader>
                        {if been {
                            view! {
                                <BarChart
                                    categories
                                    series=vec![Series::new(0, "visits", "Visits", sessions)]
                                    lines=vec![plan]
                                    format=Arc::new(|v: f64| number(v))
                                    height=200
                                    y_axis_width=28
                                    partial_last=true
                                    table=true
                                    label="Gym visits a week".to_owned()
                                />
                            }.into_any()
                        } else {
                            view! { <p class=MUTED>"Log a workout and the weeks fill in here."</p> }.into_any()
                        }}
                    </Card>
                </div>
            }
            .into_any()
        }
    }
}

fn cn_list() -> &'static str {
    ROW_LIST
}
