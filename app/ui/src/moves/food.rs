//! Move → Food & drink: what was eaten and drunk on a day, typed by the
//! owner (every figure optional), with alcohol counted in standard drinks.

use std::sync::Arc;

use leptos::prelude::*;
use move_types::{Food, FoodDay, Settings, number};
use serde_json::json;

use super::today::Unavailable;
use super::{Refusal, day_label, send, shift_day, state};
use crate::api::load;
use crate::ds::charts::{BarChart, Series};
use crate::ds::patterns::{ACTIONS, CHIPS, FIELD_ROW, HINT, MUTED, SECTION_GRID};
use crate::ds::{
    Button, CONTROL, Card, CardDescription, CardHeader, CardTitle, Field, Heading, Icon, Input,
    Lucide, METRIC_STRIP, Metric, Select, Size, Skeleton, Variant,
};

const MEALS: [&str; 5] = ["Breakfast", "Lunch", "Dinner", "Snack", "Drink"];

#[derive(Clone, Copy)]
struct Form {
    id: RwSignal<String>,
    name: RwSignal<String>,
    meal: RwSignal<String>,
    grams: RwSignal<String>,
    kcal: RwSignal<String>,
    protein: RwSignal<String>,
    carbs: RwSignal<String>,
    fat: RwSignal<String>,
    drinks: RwSignal<String>,
    error: RwSignal<Option<String>>,
}

fn shown(value: Option<f64>) -> String {
    value.map(number).unwrap_or_default()
}

impl Form {
    fn new() -> Self {
        let blank = || RwSignal::new(String::new());
        Self {
            id: blank(),
            name: blank(),
            meal: RwSignal::new(MEALS[0].to_owned()),
            grams: blank(),
            kcal: blank(),
            protein: blank(),
            carbs: blank(),
            fat: blank(),
            drinks: blank(),
            error: RwSignal::new(None),
        }
    }

    /// The figures of `food`; `whole` also takes its id and meal (a change,
    /// not a new entry like an earlier one).
    fn fill(&self, food: &Food, whole: bool) {
        if whole {
            self.id.set(food.id.clone());
            self.meal.set(food.meal.clone());
        }
        self.name.set(food.name.clone());
        self.grams.set(shown(food.grams));
        self.kcal.set(shown(food.kcal));
        self.protein.set(shown(food.protein));
        self.carbs.set(shown(food.carbs));
        self.fat.set(shown(food.fat));
        self.drinks.set(shown(food.drinks));
        self.error.set(None);
    }

    fn clear(&self) {
        let meal = self.meal.get_untracked();
        self.fill(&Food::default(), true);
        self.meal.set(meal);
    }

    fn food(&self, date: String) -> Result<Food, String> {
        let figure = |s: RwSignal<String>| super::number(&s.get_untracked());
        Ok(Food {
            id: self.id.get_untracked(),
            date,
            meal: self.meal.get_untracked(),
            name: self.name.get_untracked(),
            grams: figure(self.grams)?,
            kcal: figure(self.kcal)?,
            protein: figure(self.protein)?,
            carbs: figure(self.carbs)?,
            fat: figure(self.fat)?,
            drinks: figure(self.drinks)?,
        })
    }
}

fn figures(food: &Food) -> String {
    let mut parts = Vec::new();
    if let Some(g) = food.grams {
        parts.push(format!("{} g", number(g)));
    }
    if let Some(k) = food.kcal {
        parts.push(format!("{} kcal", number(k)));
    }
    if let Some(p) = food.protein {
        parts.push(format!("{} g protein", number(p)));
    }
    if let Some(d) = food.drinks.filter(|d| *d > 0.0) {
        parts.push(format!("{} drinks", number(d)));
    }
    parts.join(" · ")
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
    let settings = load::<Settings, _>("move_settings", move || {
        app.revision.track();
        json!({})
    });
    let known = Signal::derive(move || {
        day.data
            .get()
            .and_then(Result::ok)
            .map(|d| d.known)
            .unwrap_or_default()
    });
    let recall = move |name: &str| {
        if !form.id.get_untracked().is_empty() {
            return;
        }
        let found = known.with_untracked(|k| {
            k.iter()
                .find(|f| f.name.eq_ignore_ascii_case(name.trim()))
                .cloned()
        });
        if let Some(food) = found {
            form.fill(&food, false);
        }
    };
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
    let meals = Signal::derive(|| {
        MEALS
            .iter()
            .map(|m| ((*m).to_owned(), (*m).to_owned()))
            .collect::<Vec<_>>()
    });
    let small = |label: &'static str,
                 id: &'static str,
                 value: RwSignal<String>,
                 hint: Option<&'static str>| {
        let field = view! { <Input value id=id kind="number" min="0" step="any" /> };
        match hint {
            Some(hint) => {
                view! { <Field label id class="basis-24 flex-1" hint>{field}</Field> }.into_any()
            }
            None => view! { <Field label id class="basis-24 flex-1">{field}</Field> }.into_any(),
        }
    };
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
                        let targets = settings.data.get().and_then(Result::ok);
                        let target = |value: Option<f64>, unit: &str| {
                            value
                                .filter(|v| *v > 0.0)
                                .map(|v| vec![("Target".to_owned(), format!("{} {unit}", number(v)))])
                                .unwrap_or_default()
                        };
                        let t = d.total;
                        view! {
                            <div class=METRIC_STRIP>
                                <Metric label="Calories" facts=target(targets.as_ref().and_then(|s| s.kcal_target), "kcal")>
                                    {format!("{} kcal", number(t.kcal.round()))}
                                </Metric>
                                <Metric label="Protein" facts=target(targets.as_ref().and_then(|s| s.protein_target), "g")>
                                    {format!("{} g", number(t.protein.round()))}
                                </Metric>
                                <Metric label="Carbs">{format!("{} g", number(t.carbs.round()))}</Metric>
                                <Metric label="Fat">{format!("{} g", number(t.fat.round()))}</Metric>
                                <Metric label="Alcohol">{format!("{} drinks", number(t.drinks))}</Metric>
                            </div>
                        }.into_any()
                    }
                }}
            </Card>
            <Card>
                <CardHeader>
                    <div>
                        <CardTitle level=Heading::H2>{move || if form.id.get().is_empty() { "Add food or a drink" } else { "Change the entry" }}</CardTitle>
                        <CardDescription>"Only the name is needed; fill in the figures you know."</CardDescription>
                    </div>
                </CardHeader>
                <div class="grid gap-4">
                    <div class=FIELD_ROW>
                        <Field label="What" id="food-name" class="min-w-0 flex-[2] basis-56">
                            <input
                                id="food-name"
                                class=CONTROL
                                list="food-known"
                                placeholder="Skyr with oats"
                                autocomplete="off"
                                prop:value=move || form.name.get()
                                on:input=move |e| form.name.set(event_target_value(&e))
                                on:change=move |e| recall(&event_target_value(&e))
                            />
                            <datalist id="food-known">
                                {move || known.get().into_iter().map(|f| view! { <option value=f.name></option> }).collect_view()}
                            </datalist>
                        </Field>
                        <Field label="Meal" id="food-meal" class="basis-36 flex-1">
                            <Select value=form.meal options=meals id="food-meal" />
                        </Field>
                    </div>
                    <div class=FIELD_ROW>
                        {small("Grams", "food-grams", form.grams, None)}
                        {small("kcal", "food-kcal", form.kcal, None)}
                        {small("Protein g", "food-protein", form.protein, None)}
                        {small("Carbs g", "food-carbs", form.carbs, None)}
                        {small("Fat g", "food-fat", form.fat, None)}
                        {small("Alcohol", "food-drinks", form.drinks, Some("In standard drinks: one is about 10 g of alcohol, such as a small beer (250 ml), a small glass of wine (100 ml) or a shot (35 ml). A pint of 5% beer is about 2."))}
                    </div>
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
                                        let title = figures(&food);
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
                                        </span>
                                        <span class="flex items-center gap-1">
                                            <span class="tabular-nums text-fg-muted">{figures(&food)}</span>
                                            <Button variant=Variant::Ghost size=Size::IconSm label=format!("Change {}", food.name)
                                                on_click=Callback::new(move |_| form.fill(&kept.get_value(), true))>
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
                <Refusal error=list_error />
            </Card>
            <Card>
                <CardHeader>
                    <div>
                        <CardTitle level=Heading::H2>"The last two weeks"</CardTitle>
                        <CardDescription>"Calories a day, up to the day shown."</CardDescription>
                    </div>
                </CardHeader>
                {move || {
                    let history = day.data.get().and_then(Result::ok).map(|d| d.history).unwrap_or_default();
                    if history.iter().all(|(_, m)| m.kcal == 0.0 && m.drinks == 0.0) {
                        return view! { <p class=MUTED>"Days with food logged show here."</p> }.into_any();
                    }
                    let categories = history
                        .iter()
                        .map(|(d, _)| day_label(d).split_once(' ').map(|(_, rest)| rest.to_owned()).unwrap_or_default())
                        .collect::<Vec<_>>();
                    let titles = history
                        .iter()
                        .map(|(d, m)| format!("{} · {} g protein · {} drinks", day_label(d), number(m.protein.round()), number(m.drinks)))
                        .collect();
                    let kcal = history.iter().map(|(_, m)| Some(m.kcal)).collect();
                    view! {
                        <BarChart
                            categories
                            series=vec![Series::new(0, "kcal", "kcal", kcal)]
                            format=Arc::new(|v: f64| number(v.round()))
                            height=200
                            titles=titles
                            label_every=2
                            table=true
                            label="Calories a day".to_owned()
                        />
                    }.into_any()
                }}
            </Card>
        </div>
    }
}
