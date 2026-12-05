//! Move → Food & drink: what was eaten and drunk on a day, in the owner's
//! own words. Nothing is counted: each entry is sorted into kinds of food
//! (by Mistral, on the server), and the kinds show as the trend of the last
//! weeks. Alcohol is counted in standard drinks.

use leptos::prelude::*;
use move_types::{FOOD_GROUPS, FOOD_KINDS, Food, FoodDay, food_kind_label, number};
use serde_json::json;

use super::today::Unavailable;
use super::{Refusal, day_label, send, shift_day, state};
use crate::api::load;
use crate::ds::patterns::{ACTIONS, CHIPS, FIELD_ROW, HINT, MUTED, SECTION_GRID};
use crate::ds::{
    Button, CONTROL, Card, CardDescription, CardHeader, CardTitle, Field, Heading, Icon, Input,
    Lucide, METRIC_STRIP, Metric, Select, Size, Skeleton, StepState, TABLE, TABLE_CONTAINER, TCELL,
    TCELL_NUM, TH, TH_NUM, TROW, Variant, step_class,
};

const MEALS: [&str; 5] = ["Breakfast", "Lunch", "Dinner", "Snack", "Drink"];

#[derive(Clone, Copy)]
struct Form {
    id: RwSignal<String>,
    name: RwSignal<String>,
    meal: RwSignal<String>,
    drinks: RwSignal<String>,
    /// The kinds of the entry being changed; `None` while it is not sorted.
    kinds: RwSignal<Option<Vec<String>>>,
    /// The owner changed the kinds by hand.
    kinds_touched: RwSignal<bool>,
    error: RwSignal<Option<String>>,
}

impl Form {
    fn new() -> Self {
        Self {
            id: RwSignal::new(String::new()),
            name: RwSignal::new(String::new()),
            meal: RwSignal::new(MEALS[0].to_owned()),
            drinks: RwSignal::new(String::new()),
            kinds: RwSignal::new(None),
            kinds_touched: RwSignal::new(false),
            error: RwSignal::new(None),
        }
    }

    /// `food` as the entry to change.
    fn fill(&self, food: &Food) {
        self.id.set(food.id.clone());
        self.meal.set(food.meal.clone());
        self.name.set(food.name.clone());
        self.drinks.set(food.drinks.map(number).unwrap_or_default());
        self.kinds.set(food.kinds.clone());
        self.kinds_touched.set(false);
        self.error.set(None);
    }

    fn clear(&self) {
        let meal = self.meal.get_untracked();
        self.fill(&Food::default());
        self.meal.set(meal);
    }

    /// The entry to save. The kinds go along only when the owner set them:
    /// otherwise the server keeps or finds them.
    fn food(&self, date: String) -> Result<Food, String> {
        Ok(Food {
            id: self.id.get_untracked(),
            date,
            meal: self.meal.get_untracked(),
            name: self.name.get_untracked(),
            drinks: super::number(&self.drinks.get_untracked())?,
            kinds: self
                .kinds_touched
                .get_untracked()
                .then(|| self.kinds.get_untracked().unwrap_or_default()),
        })
    }
}

/// "Vegetables · Fish and seafood", or that the entry waits.
fn kinds_text(food: &Food) -> String {
    match &food.kinds {
        None => "Not sorted yet".to_owned(),
        Some(kinds) => kinds
            .iter()
            .map(|k| food_kind_label(k))
            .collect::<Vec<_>>()
            .join(" · "),
    }
}

fn drinks_text(food: &Food) -> Option<String> {
    food.drinks
        .filter(|d| *d > 0.0)
        .map(|d| format!("{} drinks", number(d)))
}

/// The kinds of the last two weeks, a row each: the days as a strip of
/// squares, the count, and the count of the two weeks before.
fn trends(day: &FoodDay) -> AnyView {
    let logged = day.history.iter().filter(|d| d.logged).count();
    if day.trends.is_empty() {
        let why = if logged == 0 {
            "Log what you eat and the kinds of food show here."
        } else {
            "Nothing of these days is sorted yet."
        };
        return view! { <p class=MUTED>{why}</p> }.into_any();
    }
    let before = day.logged_before > 0;
    let rows = FOOD_GROUPS
        .iter()
        .filter_map(|(group, title)| {
            let of_group: Vec<_> = day
                .trends
                .iter()
                .filter(|t| FOOD_KINDS.iter().any(|(k, _, g)| *k == t.kind && g == group))
                .cloned()
                .collect();
            (!of_group.is_empty()).then(|| {
                let kinds = of_group
                    .into_iter()
                    .map(|trend| {
                        let strip = day
                            .history
                            .iter()
                            .map(|d| {
                                let class = if d.kinds.contains(&trend.kind) {
                                    "size-2.5 rounded-sm bg-accent"
                                } else if d.logged {
                                    "size-2.5 rounded-sm bg-accent-soft"
                                } else {
                                    "size-2.5 rounded-sm border border-line"
                                };
                                view! { <span class=class title=day_label(&d.date)></span> }
                            })
                            .collect_view();
                        view! {
                            <tr class=TROW>
                                <th scope="row" class=format!("{TCELL} text-left font-normal")>{food_kind_label(&trend.kind).to_owned()}</th>
                                <td class=TCELL aria-hidden="true"><span class="flex gap-0.5">{strip}</span></td>
                                <td class=TCELL_NUM>{trend.days}</td>
                                {before.then(|| view! { <td class=format!("{TCELL_NUM} text-fg-muted")>{trend.before}</td> })}
                            </tr>
                        }
                    })
                    .collect_view();
                view! {
                    <tr>
                        <th scope="colgroup" colspan=if before { "4" } else { "3" } class="px-3 pb-1 pt-4 text-left text-xs font-semibold text-fg-muted">{*title}</th>
                    </tr>
                    {kinds}
                }
            })
        })
        .collect_view();
    view! {
        <div class=TABLE_CONTAINER>
            <table class=TABLE>
                <thead>
                    <tr>
                        <th scope="col" class=TH>"Kind of food"</th>
                        <th scope="col" class=TH aria-hidden="true">"Day by day"</th>
                        <th scope="col" class=TH_NUM>{format!("Days of {logged} logged")}</th>
                        {before.then(|| view! { <th scope="col" class=TH_NUM>{format!("Two weeks before, of {}", day.logged_before)}</th> })}
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
    .into_any()
}

#[component]
pub fn FoodPage() -> impl IntoView {
    let app = state();
    let date = RwSignal::new(app.today.get_value());
    let form = Form::new();
    let day = load::<FoodDay, _>("move_food_day", move || {
        app.revision.track();
        json!({ "date": date.get() })
    });
    let known = Signal::derive(move || {
        day.data
            .get()
            .and_then(Result::ok)
            .map(|d| d.known)
            .unwrap_or_default()
    });
    let save = move |_| match form.food(date.get_untracked()) {
        Ok(food) => send::<Food>(
            "move_save_food",
            json!({ "food": food }),
            form.error,
            move |_| form.clear(),
        ),
        Err(why) => form.error.set(Some(why)),
    };
    let list_error = RwSignal::new(None::<String>);
    let sorting = RwSignal::new(false);
    // Sorting ends with a fresh day or a refusal.
    Effect::new(move |_| {
        day.data.track();
        list_error.track();
        sorting.set(false);
    });
    let meals = Signal::derive(|| {
        MEALS
            .iter()
            .map(|m| ((*m).to_owned(), (*m).to_owned()))
            .collect::<Vec<_>>()
    });
    view! {
        <div class=SECTION_GRID>
            <Card>
                <CardHeader>
                    <div>
                        <CardTitle level=Heading::H2>{move || day_label(&date.get())}</CardTitle>
                        <CardDescription>
                            {move || if date.get() == app.today.get_value() { "Today" } else { "Another day" }}
                        </CardDescription>
                    </div>
                    <div class=ACTIONS>
                        <Button variant=Variant::Secondary size=Size::IconSm label="The day before"
                            on_click=Callback::new(move |_| date.update(|d| *d = shift_day(d, -1)))>
                            <Lucide icon=Icon::ChevronLeft size=16 />
                        </Button>
                        <Input value=date kind="date" label="Day" class="w-40" />
                        <Button variant=Variant::Secondary size=Size::IconSm label="The day after"
                            on_click=Callback::new(move |_| date.update(|d| *d = shift_day(d, 1)))>
                            <Lucide icon=Icon::ChevronRight size=16 />
                        </Button>
                    </div>
                </CardHeader>
                {move || match day.data.get() {
                    None => view! { <Skeleton class="h-24 rounded-xl" /> }.into_any(),
                    Some(Err(why)) => view! { <Unavailable why /> }.into_any(),
                    Some(Ok(d)) => {
                        let eaten = d.history.last().map(|h| h.kinds.clone()).unwrap_or_default();
                        let kinds = if eaten.is_empty() {
                            "None yet".to_owned()
                        } else {
                            eaten.iter().map(|k| food_kind_label(k)).collect::<Vec<_>>().join(", ")
                        };
                        view! {
                            <div class=METRIC_STRIP>
                                <Metric label="Logged">{d.entries.len().to_string()}</Metric>
                                <Metric label="Alcohol">{format!("{} drinks", number(d.drinks))}</Metric>
                            </div>
                            <p class=format!("{MUTED} mt-4")><span class="font-medium text-fg">"Kinds of food: "</span>{kinds}</p>
                        }.into_any()
                    }
                }}
            </Card>
            <Card>
                <CardHeader>
                    <div>
                        <CardTitle level=Heading::H2>{move || if form.id.get().is_empty() { "Add food or a drink" } else { "Change the entry" }}</CardTitle>
                        <CardDescription>"Say what it was, in your own words. It is sorted into kinds of food for you; nothing to count."</CardDescription>
                    </div>
                </CardHeader>
                <div class="grid gap-4">
                    <div class=FIELD_ROW>
                        <Field label="What" id="food-name" class="min-w-0 flex-[2] basis-56">
                            <input
                                id="food-name"
                                class=CONTROL
                                list="food-known"
                                placeholder="Chicken curry with rice and a beer"
                                autocomplete="off"
                                prop:value=move || form.name.get()
                                on:input=move |e| form.name.set(event_target_value(&e))
                            />
                            <datalist id="food-known">
                                {move || known.get().into_iter().map(|f| view! { <option value=f.name></option> }).collect_view()}
                            </datalist>
                        </Field>
                        <Field label="Meal" id="food-meal" class="basis-36 flex-1">
                            <Select value=form.meal options=meals id="food-meal" />
                        </Field>
                        <Field label="Alcohol" id="food-drinks" class="basis-28 flex-1" hint="Optional, in standard drinks; left empty it is estimated from what you wrote. One is about 10 g of alcohol: a small beer (250 ml), a small glass of wine (100 ml) or a shot (35 ml).">
                            <Input value=form.drinks id="food-drinks" kind="number" min="0" step="any" placeholder="Estimated" />
                        </Field>
                    </div>
                    {move || (!form.id.get().is_empty()).then(|| view! {
                        <div class="grid gap-1.5">
                            <span class="text-sm font-medium">"Kinds of food"</span>
                            <div class=CHIPS role="group" aria-label="Kinds of food in this entry">
                                {FOOD_KINDS.iter().map(|(key, label, _)| {
                                    let on = move || form.kinds.with(|k| k.iter().flatten().any(|k| k == key));
                                    view! {
                                        <button
                                            type="button"
                                            aria-pressed=move || on().to_string()
                                            class=move || step_class(if on() { StepState::Current } else { StepState::Upcoming })
                                            on:click=move |_| {
                                                form.kinds_touched.set(true);
                                                form.kinds.update(|kinds| {
                                                    let kinds = kinds.get_or_insert_default();
                                                    if kinds.iter().any(|k| k == key) {
                                                        kinds.retain(|k| k != key);
                                                    } else {
                                                        kinds.push((*key).to_owned());
                                                    }
                                                });
                                            }
                                        >
                                            {*label}
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                            <span class=HINT>"Put right what was sorted wrong; the same food is sorted your way from then on. A changed name is sorted anew."</span>
                        </div>
                    })}
                    <div class=ACTIONS>
                        <Button on_click=Callback::new(save)>
                            {move || if form.id.get().is_empty() { "Add" } else { "Save changes" }}
                        </Button>
                        {move || (!form.id.get().is_empty()).then(|| view! {
                            <Button variant=Variant::Ghost on_click=Callback::new(move |_| form.clear())>"Cancel"</Button>
                        })}
                    </div>
                    <Refusal error=form.error />
                    {move || {
                        let again: Vec<Food> = known.get().into_iter().take(10).collect();
                        (!again.is_empty()).then(|| view! {
                            <div class="grid gap-2 border-t border-line pt-4">
                                <span class=HINT>"Again, as last time:"</span>
                                <div class=CHIPS>
                                    {again.into_iter().map(|food| {
                                        let title = kinds_text(&food);
                                        let name = food.name.clone();
                                        view! {
                                            <Button variant=Variant::Secondary size=Size::Sm title=title on_click=Callback::new(move |_| {
                                                let entry = Food { id: String::new(), date: date.get_untracked(), ..food.clone() };
                                                send::<Food>("move_save_food", json!({ "food": entry }), form.error, |_| {});
                                            })>
                                                <Lucide icon=Icon::Plus size=12 />
                                                {name}
                                            </Button>
                                        }
                                    }).collect_view()}
                                </div>
                            </div>
                        })
                    }}
                </div>
            </Card>
            <Card>
                <CardHeader>
                    <CardTitle level=Heading::H2>"Eaten and drunk"</CardTitle>
                </CardHeader>
                {move || {
                    let entries = day.data.get().and_then(Result::ok).map(|d| d.entries).unwrap_or_default();
                    if entries.is_empty() {
                        return view! { <p class=MUTED>"Nothing logged on this day."</p> }.into_any();
                    }
                    view! {
                        <ul class="m-0 list-none p-0">
                            {entries.into_iter().map(|food| {
                                let (id, kept) = (food.id.clone(), StoredValue::new(food.clone()));
                                view! {
                                    <li class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 border-t border-line py-2 text-sm first:border-t-0">
                                        <span class="min-w-0">
                                            <span class="font-medium">{food.name.clone()}</span>
                                            <span class="ml-2 text-xs text-fg-muted">{food.meal.clone()}</span>
                                            <span class="block text-xs text-fg-muted">{kinds_text(&food)}</span>
                                        </span>
                                        <span class="flex items-center gap-1">
                                            <span class="tabular-nums text-fg-muted">{drinks_text(&food)}</span>
                                            <Button variant=Variant::Ghost size=Size::IconSm label=format!("Change {}", food.name)
                                                on_click=Callback::new(move |_| form.fill(&kept.get_value()))>
                                                <Lucide icon=Icon::Pencil size=14 />
                                            </Button>
                                            <Button variant=Variant::Ghost size=Size::IconSm label=format!("Remove {}", food.name)
                                                on_click=Callback::new(move |_| send::<()>("move_delete_food", json!({ "id": id.clone() }), list_error, |()| {}))>
                                                <Lucide icon=Icon::Trash2 size=14 />
                                            </Button>
                                        </span>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    }.into_any()
                }}
                {move || {
                    let waiting = day.data.get().and_then(Result::ok).map_or(0, |d| d.unsorted);
                    (waiting > 0).then(|| view! {
                        <div class=format!("{ACTIONS} mt-4 border-t border-line pt-4")>
                            <span class=HINT>
                                {if waiting == 1 { "1 entry is not sorted yet.".to_owned() } else { format!("{waiting} entries are not sorted yet.") }}
                            </span>
                            <Button variant=Variant::Secondary size=Size::Sm disabled=sorting on_click=Callback::new(move |_| {
                                sorting.set(true);
                                send::<u32>("move_sort_foods", json!({}), list_error, |_| {});
                            })>
                                {move || if sorting.get() { "Sorting…" } else { "Sort now" }}
                            </Button>
                        </div>
                    })
                }}
                <Refusal error=list_error />
            </Card>
            <Card>
                <CardHeader>
                    <div>
                        <CardTitle level=Heading::H2>"What you eat"</CardTitle>
                        <CardDescription>"The kinds of food of the last two weeks, up to the day shown: the days each was eaten on."</CardDescription>
                    </div>
                </CardHeader>
                {move || match day.data.get() {
                    Some(Ok(d)) => trends(&d),
                    _ => view! { <Skeleton class="h-24 rounded-xl" /> }.into_any(),
                }}
            </Card>
        </div>
    }
}
