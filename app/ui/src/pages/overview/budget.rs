//! The monthly budget (`monthly-budget.tsx`, owner view): month picker,
//! totals, outlook panels, visuals, one expandable row per envelope, the
//! budget group editor (→ `save_budget_plan`) and the extras.

use std::collections::BTreeSet;
use std::str::FromStr;

use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use rust_decimal::Decimal;
use serde::Serialize;
use this_is_giedrius_types::gateway::{BudgetGroup, BudgetPlan};
use this_is_giedrius_types::report::Dashboard;
use this_is_giedrius_types::report::allocation::CurrencyAllocation;
use this_is_giedrius_types::report::budget::{BudgetPurchase, BudgetRow, MonthlyBudget};
use wasm_bindgen::prelude::*;

use crate::api::invoke;
use crate::ds::charts::{BudgetBar, ProgressBar, fmt};
use crate::ds::sync_value;
use crate::ds::{
    Badge, CONTROL, Card, CardTone, Checkbox, Eyebrow, Heading, Help, Icon, Lucide, METRIC_STRIP,
    Metric, Select, Size, Tone, Variant, button_class, cn, money,
};
use crate::format;
use crate::pages::{f, with_report};
use crate::{Tab, state};

use super::extras::BudgetExtras;
use super::forecast::{DailyForecastPanel, next_week};
use super::month_label;
use super::visuals::{BudgetVisuals, row_color};
use crate::ds::patterns::{
    AMOUNT, AMOUNT_STRONG, CARD_TITLE, CHOICE_GRID, Disclosure, ERROR_LINE, FIELD, FIELD_LABEL,
    FIELDSET, HEADER_ROW, HINT, LEDGER_ROW, PAGE_TITLE, PENDING_CARD, PLAIN_LIST, SELECT_CHEVRON,
    SELECT_WRAP, SUBLINE, SUBSECTION, TITLE,
};

#[wasm_bindgen(inline_js = "
export function random_uuid() {
  if (crypto.randomUUID) return crypto.randomUUID();
  const b = crypto.getRandomValues(new Uint8Array(16));
  b[6] = (b[6] & 15) | 64; b[8] = (b[8] & 63) | 128;
  const h = [...b].map((x) => x.toString(16).padStart(2, '0')).join('');
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}
")]
extern "C" {
    fn random_uuid() -> String;
}

#[derive(Serialize)]
struct PlanArgs {
    plan: BudgetPlan,
}

/// The group being added or edited, against the plan it belongs to.
#[derive(Clone, Debug, PartialEq)]
struct Editor {
    plan: BudgetPlan,
    adding: bool,
    account_id: String,
    id: String,
    name: String,
    amount: String,
    source_groups: Vec<String>,
    categories: Vec<String>,
    transaction_ids: Vec<String>,
    /// Cut order: blank never cuts, 1 protects most.
    importance: String,
    /// The lowest the group may be cut to; blank is 0.
    floor: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    SourceGroups,
    Categories,
    Purchases,
}

impl Editor {
    fn list(&self, pick: Pick) -> &Vec<String> {
        match pick {
            Pick::SourceGroups => &self.source_groups,
            Pick::Categories => &self.categories,
            Pick::Purchases => &self.transaction_ids,
        }
    }

    fn list_mut(&mut self, pick: Pick) -> &mut Vec<String> {
        match pick {
            Pick::SourceGroups => &mut self.source_groups,
            Pick::Categories => &mut self.categories,
            Pick::Purchases => &mut self.transaction_ids,
        }
    }

    fn name_taken(&self) -> bool {
        let name = self.name.trim().to_lowercase();
        self.plan
            .groups
            .iter()
            .any(|g| g.id != self.id && g.name.to_lowercase() == name)
    }

    /// `/^\d+(\.\d+)?$/` with no more decimals than the currency has.
    fn valid_amount(&self) -> bool {
        let text = self.amount.as_str();
        let (whole, fraction) = text.split_once('.').unwrap_or((text, "0"));
        !whole.is_empty()
            && !fraction.is_empty()
            && whole
                .bytes()
                .chain(fraction.bytes())
                .all(|b| b.is_ascii_digit())
            && Decimal::from_str(text)
                .is_ok_and(|d| d.normalize().scale() <= u32::from(self.plan.currency.minor_unit))
    }

    /// Blank, or a whole number from 1 to 255.
    fn parsed_importance(&self) -> Result<Option<u8>, ()> {
        match self.importance.trim() {
            "" => Ok(None),
            text => match text.parse::<u8>() {
                Ok(n) if n >= 1 => Ok(Some(n)),
                _ => Err(()),
            },
        }
    }

    /// Blank, or a non-negative amount.
    fn parsed_floor(&self) -> Result<Option<Decimal>, ()> {
        match self.floor.trim() {
            "" => Ok(None),
            text => match Decimal::from_str(text) {
                Ok(d) if d >= Decimal::ZERO => Ok(Some(d)),
                _ => Err(()),
            },
        }
    }

    fn valid_ranking(&self) -> bool {
        self.parsed_importance().is_ok() && self.parsed_floor().is_ok()
    }

    /// The other group of this plan that already uses `value`.
    fn assigned(&self, pick: Pick, value: &str) -> Option<String> {
        self.plan
            .groups
            .iter()
            .find(|g| {
                g.id != self.id
                    && match pick {
                        Pick::SourceGroups => &g.source_groups,
                        Pick::Categories => &g.categories,
                        Pick::Purchases => &g.transaction_ids,
                    }
                    .iter()
                    .any(|v| v == value)
            })
            .map(|g| g.name.clone())
    }
}

/// The budget panels' shared state, provided by `Overview`; it outlives
/// report refreshes so notices stay.
#[derive(Clone, Copy, Debug)]
pub struct PanelState {
    selection: RwSignal<String>,
    editor: RwSignal<Option<Editor>>,
    busy: RwSignal<bool>,
    error: RwSignal<String>,
    notice: RwSignal<String>,
    confirm_remove: RwSignal<bool>,
    add_button: NodeRef<html::Button>,
    /// The spending trajectory's group (`all` for every group).
    trajectory: RwSignal<String>,
}

impl PanelState {
    pub fn new() -> Self {
        Self {
            selection: RwSignal::new(String::new()),
            editor: RwSignal::new(None),
            busy: RwSignal::new(false),
            error: RwSignal::new(String::new()),
            notice: RwSignal::new(String::new()),
            confirm_remove: RwSignal::new(false),
            add_button: NodeRef::new(),
            trajectory: RwSignal::new("all".to_owned()),
        }
    }

    fn edit(&self, plan: &BudgetPlan, group: Option<&BudgetGroup>) {
        self.error.set(String::new());
        self.notice.set(String::new());
        self.confirm_remove.set(false);
        self.editor.set(Some(Editor {
            plan: plan.clone(),
            adding: group.is_none(),
            account_id: group.and_then(|g| g.account_id.clone()).unwrap_or_default(),
            id: group.map_or_else(random_uuid, |g| g.id.clone()),
            name: group.map(|g| g.name.clone()).unwrap_or_default(),
            amount: group.map(|g| g.amount.to_string()).unwrap_or_default(),
            source_groups: group.map(|g| g.source_groups.clone()).unwrap_or_default(),
            categories: group.map(|g| g.categories.clone()).unwrap_or_default(),
            transaction_ids: group.map(|g| g.transaction_ids.clone()).unwrap_or_default(),
            importance: group
                .and_then(|g| g.importance)
                .map(|n| n.to_string())
                .unwrap_or_default(),
            floor: group
                .and_then(|g| g.floor)
                .map(|f| f.to_string())
                .unwrap_or_default(),
        }));
    }

    /// Open the editor on a new line with a name and amount filled in.
    fn edit_new(&self, plan: &BudgetPlan, group: &BudgetGroup) {
        self.edit(plan, Some(group));
        self.editor.update(|e| {
            if let Some(e) = e {
                e.adding = true;
            }
        });
    }

    fn close(&self) {
        self.editor.set(None);
        self.confirm_remove.set(false);
        self.error.set(String::new());
        if let Some(button) = self.add_button.get_untracked() {
            let _ = button.focus();
        }
    }

    fn save(self, remove: bool) {
        let Some(editor) = self.editor.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let minor = u32::from(editor.plan.currency.minor_unit);
        let amount = if remove {
            Decimal::ZERO
        } else {
            let mut d = Decimal::from_str(&editor.amount)
                .unwrap_or_default()
                .round_dp(minor);
            d.rescale(minor);
            d
        };
        let group = BudgetGroup {
            id: editor.id.clone(),
            name: editor.name.trim().to_owned(),
            amount,
            source_groups: editor.source_groups.clone(),
            categories: editor.categories.clone(),
            transaction_ids: editor.transaction_ids.clone(),
            account_id: (!editor.account_id.is_empty()).then(|| editor.account_id.clone()),
            importance: editor.parsed_importance().unwrap_or_default(),
            floor: editor.parsed_floor().unwrap_or_default().map(|mut f| {
                f = f.round_dp(minor);
                f.rescale(minor);
                f
            }),
        };
        let mut plan = editor.plan.clone();
        if remove {
            plan.groups.retain(|g| g.id != group.id);
        } else if editor.adding {
            plan.groups.push(group);
        } else {
            for g in &mut plan.groups {
                if g.id == group.id {
                    *g = group.clone();
                }
            }
        }
        let month = month_label(&plan.month);
        self.busy.set(true);
        self.error.set(String::new());
        let app = state();
        spawn_local(async move {
            match invoke::<BudgetPlan>("save_budget_plan", &PlanArgs { plan }).await {
                Ok(_) => {
                    self.editor.set(None);
                    self.confirm_remove.set(false);
                    self.notice.set(if remove {
                        "Budget group removed. Its spending remains visible.".into()
                    } else {
                        format!("Saved for {month}.")
                    });
                    app.refresh();
                    if let Some(button) = self.add_button.get_untracked() {
                        let _ = button.focus();
                    }
                }
                Err(e) => self.error.set(if e.is_empty() {
                    "Could not save this budget.".into()
                } else {
                    e
                }),
            }
            self.busy.set(false);
        });
    }
}

#[component]
pub fn MonthlyBudgetPanel() -> impl IntoView {
    let s = expect_context::<PanelState>();
    with_report(move |report| {
        let report = StoredValue::new(report.clone());
        // Only the month picker re-renders the panel; editing is fine-grained.
        move || {
            let selection = s.selection.get();
            report.with_value(|r| panel(r, &selection, s))
        }
    })
}

fn key(budget: &MonthlyBudget) -> String {
    format!("{}:{}", budget.plan.month, budget.plan.currency.code)
}

/// `2026-10-01` for the month the report runs through.
fn current_month(report: &Dashboard) -> String {
    let through = &report.monthly_spending.through;
    format!("{}-01", &through[..7.min(through.len())])
}

/// The budget the month picker shows: the picked one, else the first (the
/// page's default month). Every budget panel uses this, so they agree.
fn selected<'a>(report: &'a Dashboard, selection: &str) -> Option<&'a MonthlyBudget> {
    let budgets = &report.monthly_budgets;
    budgets
        .iter()
        .find(|b| key(b) == selection)
        .or_else(|| budgets.first())
}

fn is_current(report: &Dashboard, budget: &MonthlyBudget) -> bool {
    budget.plan.month == current_month(report)
}

/// `overview.week` draws only for this month's budget.
pub fn week_shown() -> bool {
    super::report_is(|r| selected(r, &picked_selection()).is_some_and(|b| is_current(r, b)))
}

/// `overview.trajectory` and `overview.extras` draw only with a budget.
pub fn budget_shown() -> bool {
    super::report_is(|r| selected(r, &picked_selection()).is_some())
}

/// The picked budget month; the default month off Overview (no panels' state there).
fn picked_selection() -> String {
    use_context::<PanelState>().map_or_else(String::new, |s| s.selection.get())
}

fn allocation_for(report: &Dashboard, budget: &MonthlyBudget) -> Option<CurrencyAllocation> {
    report
        .monthly_allocation
        .as_ref()
        .and_then(|a| {
            a.currencies
                .iter()
                .find(|c| c.currency.code == budget.plan.currency.code)
        })
        .cloned()
}

/// This month: the wiggle room. Another month: what is left, or short (negative).
fn available(allocation: Option<&CurrencyAllocation>, is_current: bool) -> Option<Decimal> {
    allocation.map(|a| {
        if is_current {
            a.current_wiggle_room
        } else if a.next_shortfall > Decimal::ZERO {
            -a.next_shortfall
        } else {
            a.next_wiggle_room
        }
    })
}

/// "€spent of €planned" for the picked budget month.
pub fn summary(report: &Dashboard) -> Option<String> {
    let b = selected(report, &picked_selection())?;
    let unit = &b.plan.currency;
    Some(format!(
        "{} of {}",
        money(b.spent, unit),
        money(b.planned, unit)
    ))
}

/// A panel that follows the month picked in the budget panel.
fn for_selected(
    f: impl Fn(&Dashboard, &MonthlyBudget) -> Option<AnyView> + Copy + Send + Sync + 'static,
) -> AnyView {
    with_report(move |report| {
        let report = StoredValue::new(report.clone());
        move || {
            let selection = picked_selection();
            report.with_value(|r| selected(r, &selection).and_then(|b| f(r, b)))
        }
    })
    .into_any()
}

/// The `overview.week` panel: the daily forecast while the picked month is this one.
pub fn week() -> AnyView {
    for_selected(|report, budget| {
        is_current(report, budget).then(|| {
            let code = budget.plan.currency.code.clone();
            view! { <DailyForecastPanel report=report.clone() currency_code=code /> }.into_any()
        })
    })
}

/// "≈ €X" expected over the next seven days, as the week panel shows it.
pub fn week_summary(report: &Dashboard) -> Option<String> {
    let budget = selected(report, &picked_selection())?;
    if !is_current(report, budget) {
        return None;
    }
    let forecast = report
        .daily_forecasts
        .iter()
        .find(|d| d.currency.code == budget.plan.currency.code)?;
    Some(format!(
        "\u{2248} {}",
        money(next_week(forecast), &forecast.currency)
    ))
}

/// The `overview.trajectory` panel (not movable: Overview always provides the state).
pub fn trajectory() -> AnyView {
    let s = expect_context::<PanelState>();
    for_selected(move |report, budget| {
        Some(
            view! {
                <BudgetVisuals
                    budget=budget.clone()
                    allocation=allocation_for(report, budget)
                    current_month=current_month(report)
                    selection=s.trajectory
                />
            }
            .into_any(),
        )
    })
}

/// The `overview.extras` panel.
pub fn extras() -> AnyView {
    for_selected(|report, budget| {
        let available = available(
            allocation_for(report, budget).as_ref(),
            is_current(report, budget),
        );
        Some(
            view! { <BudgetExtras report=report.clone() budget=budget.clone() available=available /> }
                .into_any(),
        )
    })
}

fn panel(report: &Dashboard, selection: &str, s: PanelState) -> AnyView {
    let Some(budget) = selected(report, selection) else {
        return view! {
            <Card class=PENDING_CARD>
                <h2 class=CARD_TITLE>"Monthly budget"</h2>
                <span title="Refresh after the finance service is updated."><Badge tone=Tone::Outline>"Unavailable"</Badge></span>
            </Card>
        }
        .into_any();
    };
    let plan = budget.plan.clone();
    let unit = plan.currency.clone();
    let m = {
        let unit = unit.clone();
        move |v: Decimal| money(v, &unit)
    };
    let is_current = is_current(report, budget);
    let allocation = allocation_for(report, budget);
    let savings = available(allocation.as_ref(), is_current);

    // Choices for the editor.
    let groups: BTreeSet<String> = report
        .time_trends
        .currencies
        .iter()
        .flat_map(|c| c.groups.iter().filter_map(|g| g.group.clone()))
        .chain(report.custom_spending_groups.iter().cloned())
        .chain(
            plan.groups
                .iter()
                .flat_map(|g| g.source_groups.iter().cloned()),
        )
        .collect();
    let categories: BTreeSet<String> = report
        .monthly_spending
        .mappings
        .iter()
        .map(|m| m.category.clone())
        .chain(report.monthly_spending.currencies.iter().flat_map(|c| {
            c.groups
                .iter()
                .flat_map(|g| g.stores.iter().filter_map(|s| s.category.clone()))
        }))
        .chain(
            plan.groups
                .iter()
                .flat_map(|g| g.categories.iter().cloned()),
        )
        .collect();
    let accounts: Vec<(String, String)> = report
        .cash_overview
        .accounts
        .iter()
        .map(|a| (a.account_id.clone(), a.name.clone()))
        .collect();

    let options: Vec<(String, String)> = report
        .monthly_budgets
        .iter()
        .map(|b| {
            (
                key(b),
                format!("{} in {}", month_label(&b.plan.month), b.plan.currency.code),
            )
        })
        .collect();
    let picked = RwSignal::new(key(budget));
    Effect::new(move |first: Option<()>| {
        let value = picked.get();
        if first.is_some() {
            s.selection.set(value);
            s.notice.set(String::new());
            s.error.set(String::new());
        }
    });

    let savings_label = if savings.is_some_and(|v| v < Decimal::ZERO) {
        "Short this month"
    } else if is_current {
        "Available to save"
    } else {
        "Unallocated next month"
    };
    // Expected income is its own field so the headline never counts money that has not arrived.
    let mut totals = vec![
        ("Planned", m(budget.planned), false),
        ("Spent", m(budget.spent), false),
        (
            savings_label,
            savings.map_or("—".to_owned(), |v| m(v.abs())),
            false,
        ),
    ];
    if let Some(a) = &allocation {
        if is_current {
            totals.push(("In savings", m(a.savings_balance), false));
            totals.push((
                "Savings by month end",
                m((a.current_wiggle_room + a.savings_balance).max(Decimal::ZERO)),
                false,
            ));
            if a.current_expected_income > Decimal::ZERO {
                totals.push(("Expected extra income", m(a.current_expected_income), false));
                totals.push(("With that income", m(a.current_planned_wiggle_room), false));
            }
        } else {
            totals.push(("Expected extra income", m(a.next_expected_income), false));
        }
    }
    let totals = totals
        .into_iter()
        .map(|(label, value, negative)| {
            view! {
                <Metric label=label>
                    <span class=if negative { "text-over-fg" } else { "" }>{value}</span>
                </Metric>
            }
        })
        .collect_view();

    let editing = move || s.busy.get() || s.editor.with(Option::is_some);
    let plan_for_add = plan.clone();
    let add_button = view! {
        <button
            type="button"
            node_ref=s.add_button
            class=button_class(Variant::Primary, Size::Md)
            disabled=editing
            on:click=move |_| s.edit(&plan_for_add, None)
        >
            <Lucide icon=Icon::Plus size=16 />
            " Add budget group"
        </button>
    };

    let rows = {
        let mut rows = vec![budget_row(budget, &budget.fixed, Kind::Fixed, s)];
        rows.extend(
            budget
                .groups
                .iter()
                .map(|row| budget_row(budget, row, Kind::Group, s)),
        );
        if budget.extras.planned > Decimal::ZERO || budget.extras.spent > Decimal::ZERO {
            rows.push(budget_row(budget, &budget.extras, Kind::Extras, s));
        }
        // An event's days: its share of the month against what is spent.
        rows.extend(
            budget
                .events
                .iter()
                // An event with nothing this month is an empty row.
                .filter(|row| row.planned != Decimal::ZERO || row.spent != Decimal::ZERO)
                .map(|row| budget_row(budget, row, Kind::Event, s)),
        );
        rows.push(budget_row(budget, &budget.unplanned, Kind::Unplanned, s));
        rows
    };

    // The same three numbers as the header and the on-track headline.
    let net = budget.planned - budget.spent;
    let totals_row = {
        let cell = "sm:text-right before:mb-1 before:block before:text-xs before:font-normal before:text-fg-muted before:content-[attr(data-label)] sm:before:hidden";
        view! {
            <div class="grid grid-cols-3 gap-x-2 gap-y-4 border-b border-border bg-card-muted px-3 py-4 text-sm font-semibold tabular-nums sm:grid-cols-[minmax(0,1.8fr)_repeat(3,minmax(105px,1fr))] sm:items-center sm:gap-4">
                <span class="col-span-3 sm:col-span-1 sm:pl-6.5">"Total"</span>
                <span data-label="Planned" class=cell>{m(budget.planned)}</span>
                <span data-label="Spent" class=cell>{m(budget.spent)}</span>
                <span data-label="Remaining" class=cn([cell, if net < Decimal::ZERO { "text-over-fg" } else { "" }])>
                    {if net < Decimal::ZERO { format!("\u{2212}{}", m(-net)) } else { m(net) }}
                </span>
            </div>
        }
    };

    let editor_form = editor_form(
        budget.purchases.clone(),
        groups.into_iter().collect(),
        categories.into_iter().collect(),
        accounts,
        s,
    );

    // Lines never met: suggest a plan recent spending can meet, in the editor.
    let overruns = budget
        .overruns
        .iter()
        .map(|o| {
            let group = plan.groups.iter().find(|g| g.id == o.group_id).cloned();
            let plan = plan.clone();
            let suggested = o.suggested;
            let text = format!(
                "{} has gone over plan {} months in a row (since {}), averaging {} against {} planned.",
                o.name,
                o.months_over,
                format::month_long(&o.since[..7.min(o.since.len())]),
                m(o.average),
                m(o.planned),
            );
            view! {
                <div class="my-4 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-card-muted p-3 text-sm" role="note">
                    <span class="min-w-0 flex-1 break-words">
                        {text}
                        <small class="mt-1 block text-xs text-fg-muted">
                            "A plan you can keep beats one that is always blown. Raise it, or cut back and keep it."
                        </small>
                    </span>
                    {group.map(|g| view! {
                        <button
                            type="button"
                            class=button_class(Variant::Secondary, Size::Sm)
                            disabled=editing
                            on:click=move |_| {
                                let mut g = g.clone();
                                g.amount = suggested;
                                s.edit(&plan, Some(&g));
                            }
                        >
                            {format!("Plan {}", m(suggested))}
                        </button>
                    })}
                </div>
            }
        })
        .collect_view();

    // One-offs that keep coming are a monthly cost: suggest a line for them.
    let recurring = budget.recurring_extras.clone().map(|r| {
        let plan = plan.clone();
        let monthly = r.monthly;
        let months = r
            .months
            .iter()
            .filter(|(_, v)| *v > Decimal::ZERO)
            .map(|(month, v)| format!("{} {}", format::month_short(&month[..7.min(month.len())]), m(*v)))
            .collect::<Vec<_>>()
            .join(", ");
        let text = format!(
            "One-off payments came in {} of the last {} months ({months}). They are a regular cost: set aside {} a month for them.",
            r.months_with_extras,
            r.months.len(),
            m(monthly),
        );
        view! {
            <div class="my-4 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-card-muted p-3 text-sm" role="note">
                <span class="min-w-0 flex-1 break-words">{text}</span>
                <button
                    type="button"
                    class=button_class(Variant::Secondary, Size::Sm)
                    disabled=editing
                    on:click=move |_| {
                        let group = BudgetGroup {
                            id: "one-offs".to_owned(),
                            name: "One-off payments pot".to_owned(),
                            amount: monthly,
                            source_groups: Vec::new(),
                            categories: Vec::new(),
                            transaction_ids: Vec::new(),
                            account_id: None,
                            importance: None,
                            floor: None,
                        };
                        s.edit_new(&plan, &group);
                    }
                >
                    {format!("Add a {} pot", m(monthly))}
                </button>
            </div>
        }
    });

    view! {
        <section class="flat-section min-w-0 text-fg" aria-label="Monthly budget">
            <header class="flex flex-col items-start justify-between gap-5 pb-6 sm:flex-row sm:items-center">
                <div>
                    <Eyebrow level=Heading::P>"YOUR PLAN"</Eyebrow>
                    <h2 class=PAGE_TITLE>"Monthly budget"</h2>
                </div>
                <div class="flex w-full flex-wrap items-center gap-3 sm:w-auto">
                    <div class="min-w-48 flex-1 sm:flex-none">
                        <Select
                            label="Budget month and currency"
                            value=picked
                            options=options
                            disabled=Signal::derive(editing)
                        />
                    </div>
                    {add_button}
                </div>
            </header>
            // This month's totals are the top strip and the outlook lives
            // under Spending; another month still shows its own totals.
            {(!is_current).then(|| view! {
                <div class=cn([METRIC_STRIP, "pb-8 xl:grid-cols-[repeat(auto-fit,minmax(11rem,1fr))]"])>
                    {totals}
                </div>
            })}
            {move || {
                let notice = s.notice.get();
                (!notice.is_empty()).then(|| view! { <p class="my-4 text-sm" role="status">{notice}</p> })
            }}
            {move || {
                let error = s.error.get();
                (!error.is_empty())
                    .then(|| view! { <p class="my-4 text-sm text-negative-fg" role="alert">{error}</p> })
            }}
            {overruns}
            {recurring}
            {editor_form}
            <div
                class="hidden grid-cols-[minmax(0,1.8fr)_repeat(3,minmax(105px,1fr))] gap-4 border-b border-border px-3 py-4 text-xs text-fg-muted sm:grid [&>:not(:first-child)]:text-right"
                aria-hidden="true"
            >
                <span>"Budget group"</span>
                <span>"Planned"</span>
                <span>"Spent"</span>
                <span>"Remaining"</span>
            </div>
            {rows}
            {totals_row}
        </section>
    }
    .into_any()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Fixed,
    Group,
    Unplanned,
    Extras,
    /// An event's days in this month.
    Event,
}

fn budget_row(budget: &MonthlyBudget, row: &BudgetRow, kind: Kind, s: PanelState) -> AnyView {
    let app = state();
    let plan = budget.plan.clone();
    let unit = plan.currency.clone();
    let m = {
        let unit = unit.clone();
        move |v: Decimal| money(v, &unit)
    };
    let over = kind == Kind::Group && row.remaining < Decimal::ZERO;
    let group = plan.groups.iter().find(|g| g.id == row.id).cloned();
    let width = if row.planned > Decimal::ZERO {
        (f(row.spent) / f(row.planned) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let color = row_color(budget, &row.id);
    let category_total = row
        .categories
        .iter()
        .map(|c| f(c.spent).max(0.0))
        .sum::<f64>()
        .max(1.0);
    let target = if kind == Kind::Unplanned {
        None
    } else {
        Some(row.id.as_str())
    };
    let purchases: Vec<BudgetPurchase> = budget
        .purchases
        .iter()
        .filter(|p| p.budget_group_id.as_deref() == target)
        .cloned()
        .collect();
    let subtitle = match kind {
        Kind::Fixed => "Bills & recurring payments".to_owned(),
        Kind::Extras if row.scheduled > Decimal::ZERO => {
            format!("One-off payments, {} due", m(row.scheduled))
        }
        Kind::Extras => "One-off payments, all paid".into(),
        Kind::Event => "Event, this month's share".into(),
        Kind::Unplanned if !row.expected.is_empty() => "Estimate from past months".into(),
        Kind::Unplanned => "Not in any group".into(),
        Kind::Group => match &group {
            Some(g) if g.source_groups.iter().any(|n| *n != row.name) => g.source_groups.join(", "),
            _ => "Monthly allowance".into(),
        },
    };
    let cell = "sm:text-right sm:tabular-nums before:mb-1 before:block before:text-xs before:font-normal before:text-fg-muted before:content-[attr(data-label)] sm:before:hidden";
    // The unplanned row has a plan only when the outlook estimates one.
    let no_plan = kind == Kind::Unplanned && row.expected.is_empty();
    // An estimate is marked as one, never shown as a firm plan.
    let estimate = kind == Kind::Unplanned && !no_plan;
    let planned = if no_plan {
        "—".to_owned()
    } else if estimate {
        format!("≈ {}", m(row.planned))
    } else {
        m(row.planned)
    };
    let remaining = if no_plan {
        "—".to_owned()
    } else if estimate {
        format!("≈ {}", m(row.remaining))
    } else if over {
        format!("\u{2212}{}", m(row.remaining.abs()))
    } else {
        m(row.remaining)
    };
    let progress = (row.planned > Decimal::ZERO && !no_plan).then(|| {
        let color = color.clone();
        view! {
            <span class="mt-2.5 block h-1 max-w-44 overflow-hidden rounded-pill bg-soft">
                <i
                    class=if over { "block h-full rounded-pill bg-over" } else { "block h-full rounded-pill " }
                    style:width=format!("{width}%")
                    style:background=(!over).then_some(color)
                ></i>
            </span>
        }
    });
    let edit = group.clone().map(|g| {
        let editing = move || s.busy.get() || s.editor.with(Option::is_some);
        let plan = plan.clone();
        view! {
            <div class="flex items-center justify-between gap-3 text-sm text-fg-muted">
                <span>"Spending by category"</span>
                <button
                    type="button"
                    class=button_class(Variant::Secondary, Size::Sm)
                    disabled=editing
                    on:click=move |_| s.edit(&plan, Some(&g))
                >
                    <Lucide icon=Icon::Pencil size=14 />
                    " Edit group"
                </button>
            </div>
        }
    });
    let used = (group.is_some() && row.planned > Decimal::ZERO).then(|| {
        let unit = unit.clone();
        view! {
            <BudgetBar
                class="mt-3"
                label="Budget used"
                spent=f(row.spent)
                limit=f(row.planned)
                format=fmt(move |n| money(Decimal::try_from(n).unwrap_or_default(), &unit))
            />
        }
    });
    let categories = if row.categories.is_empty() {
        view! {
            <p class="mt-2 text-xs text-fg-muted">
                {if kind == Kind::Unplanned { "All recorded spending is covered by your groups." } else { "No spending recorded yet." }}
            </p>
        }
        .into_any()
    } else {
        view! {
            <ul class=PLAIN_LIST>
                {row
                    .categories
                    .iter()
                    .map(|c| {
                        let count = format!(
                            "{} transaction{}",
                            c.count,
                            if c.count == 1 { "" } else { "s" },
                        );
                        let refund = (c.spent < Decimal::ZERO).then_some("Refund");
                        view! {
                            <li class=LEDGER_ROW>
                                <span class="min-w-0 max-w-md flex-1">
                                    <ProgressBar
                                        label=c.category.clone().unwrap_or_else(|| "Uncategorized".into())
                                        value=f(c.spent).max(0.0)
                                        max=category_total
                                    />
                                    <small class=cn([SUBLINE, "flex flex-wrap gap-x-2"])>
                                        <span>{count}</span>
                                        {refund.map(|r| view! { <span>{r}</span> })}
                                    </small>
                                </span>
                                <strong class="whitespace-nowrap text-right font-medium tabular-nums">{m(c.spent)}</strong>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
        }
        .into_any()
    };
    let expected = (!row.expected.is_empty()).then(|| {
        view! {
            <ul class=PLAIN_LIST aria-label="Estimates still to pay">
                {row
                    .expected
                    .iter()
                    .map(|(label, amount)| {
                        view! {
                            <li class=LEDGER_ROW>
                                <span>
                                    {label.clone()}
                                    <small class=SUBLINE>"Estimate from past months"</small>
                                </span>
                                <strong class=AMOUNT_STRONG>{m(*amount)}</strong>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
        }
    });
    let bills_link = (kind == Kind::Fixed).then(|| {
        view! {
            <a
                class="mt-3 block text-sm underline underline-offset-2"
                href="?view=fixed-spending"
                on:click=move |e| {
                    e.prevent_default();
                    app.go(Tab::Plan);
                }
            >
                "Manage bills & recurring payments"
            </a>
        }
    });
    let purchase_list = (!purchases.is_empty()).then(|| {
        let count = purchases.len();
        let rows = purchases
            .into_iter()
            .map(|p| {
                // A linked Tikkie shows on its purchase: what it cost the owner.
                let mut note = vec![p.occurred_on.clone()];
                match (&p.paid_back, &p.repays) {
                    (Some(back), _) => {
                        note.push(format!("{} paid back", m(*back)));
                        note.push(format!("Your share {}", m(p.amount - *back)));
                    }
                    (None, Some(origin)) => note.push(format!("Money back for {origin}")),
                    (None, None) => {}
                }
                view! {
                    <li class=LEDGER_ROW>
                        <span>
                            {p.description.clone()}
                            <small class=cn([SUBLINE, "flex flex-wrap gap-x-2"])>
                                {note.into_iter().map(|n| view! { <span>{n}</span> }).collect_view()}
                            </small>
                        </span>
                        <strong class=AMOUNT_STRONG>{m(p.amount)}</strong>
                    </li>
                }
            })
            .collect_view();
        view! {
            <Disclosure class="mt-3" summary_class="text-sm" summary=format!("Purchases ({count})")>
                <ul class=PLAIN_LIST>{rows}</ul>
            </Disclosure>
        }
    });
    // A week is easier to act on than a month already blown by the 10th.
    let week = row.week.as_ref().map(|w| {
        let (text, class) = if w.left < Decimal::ZERO {
            (format!("{} over this week", m(-w.left)), "text-over-fg")
        } else {
            (format!("{} left this week", m(w.left)), "text-fg-muted")
        };
        let title = format!(
            "This week's share: {} of what was left on {}, spread over the rest of the month{}. Spent {} so far.",
            m(w.limit),
            format::date(&w.starts),
            if w.follows_pattern { " by when you usually spend (weekdays, part of the month)" } else { " evenly" },
            m(w.spent)
        );
        view! { <small class=cn(["mt-1 block text-xs font-normal", class]) title=title>{text}</small> }
    });
    let history = budget
        .history_months
        .iter()
        .enumerate()
        .map(|(i, month)| {
            view! {
                <span class="grid gap-2 text-xs">
                    <small class="text-fg-muted">{format::month_short(&month[..7.min(month.len())])}</small>
                    <strong class=AMOUNT>{m(row.history.get(i).copied().unwrap_or_default())}</strong>
                </span>
            }
        })
        .collect_view();
    view! {
        <Disclosure
            class="group border-b border-border"
            summary_class="grid list-none grid-cols-3 gap-x-2 gap-y-4 px-3 py-4 text-sm hover:bg-card-muted focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-ring sm:grid-cols-[minmax(0,1.8fr)_repeat(3,minmax(105px,1fr))] sm:items-center sm:gap-4 sm:px-7 [&::-webkit-details-marker]:hidden"
            summary=view! {
                <span class="col-span-3 flex min-w-0 items-center gap-2.5 sm:col-span-1">
                    <Lucide icon=Icon::ChevronDown size=16 class="-rotate-90 text-fg-muted group-open:rotate-0" />
                    <span class="min-w-0 flex-1">
                        <strong class="font-semibold">
                            <i class="mr-2 inline-block size-2 rounded-[2px] align-middle" style:background=color></i>
                            {row.name.clone()}
                        </strong>
                        <small class="mt-1 block text-xs leading-snug text-fg-muted">{subtitle}</small>
                        {progress}
                    </span>
                </span>
                <span data-label=if estimate { "Expected" } else { "Planned" } class=cn([cell, if estimate { "text-fg-muted" } else { "" }])>{planned}</span>
                <span data-label="Spent" class=cell>{m(row.spent)}</span>
                <span data-label="Remaining" class=cn([cell, if estimate { "text-fg-muted" } else { "font-semibold" }, if over { "text-over-fg" } else { "" }])>
                    {remaining}
                    {week}
                </span>
            }
        >
            <div class="px-3 pb-5 pt-1.5 sm:pl-9.5">
                {edit}
                {used}
                {categories}
                {expected}
                {bills_link}
                {purchase_list}
                <Disclosure class="mt-3" summary_class="text-sm" summary="Spending history">
                    <Help text="Using this group's current category selection." />
                    <div class="mt-3.5 grid grid-cols-3 gap-3 sm:grid-cols-6">{history}</div>
                </Disclosure>
            </div>
        </Disclosure>
    }
    .into_any()
}

const CHOICE: &str = "flex items-start gap-2 rounded-md border border-border p-2 text-xs has-[button:disabled]:opacity-45";
const CHOICE_HINT: &str = "mt-1 flex flex-wrap gap-x-2 text-eyebrow text-fg-muted";

/// One checkbox choice of the editor; `other` names the group that already has it.
fn choice(
    pick: Pick,
    value: String,
    label: String,
    hint: Vec<String>,
    other: Option<String>,
    with_title: bool,
    s: PanelState,
) -> impl IntoView {
    let checked = {
        let value = value.clone();
        Signal::derive(move || {
            s.editor
                .with(|e| e.as_ref().is_some_and(|e| e.list(pick).contains(&value)))
        })
    };
    let toggle = Callback::new(move |_: bool| {
        s.editor.update(|e| {
            if let Some(e) = e {
                let list = e.list_mut(pick);
                if let Some(i) = list.iter().position(|v| *v == value) {
                    list.remove(i);
                } else {
                    list.push(value.clone());
                }
            }
        });
    });
    let disabled = other.is_some();
    let title = other
        .as_ref()
        .filter(|_| with_title)
        .map(|o| format!("Already in {o}"));
    // Each fact its own item: the hint's parts, then where it already is.
    let mut small = hint;
    small.extend(other.as_ref().map(|o| format!("In {o}")));
    view! {
        <label class=CHOICE title=title>
            <span class="mt-0.5 flex">
                <Checkbox checked=checked on_change=toggle disabled=Signal::derive(move || disabled || s.busy.get()) />
            </span>
            <span>{label}{(!small.is_empty()).then(|| view! {
                <small class=CHOICE_HINT>
                    {small.into_iter().map(|t| view! { <span>{t}</span> }).collect_view()}
                </small>
            })}</span>
        </label>
    }
}

fn editor_form(
    purchases: Vec<BudgetPurchase>,
    groups: Vec<String>,
    categories: Vec<String>,
    accounts: Vec<(String, String)>,
    s: PanelState,
) -> impl IntoView {
    let data = StoredValue::new((purchases, groups, categories, accounts));
    view! {
        <Show when=move || s.editor.with(Option::is_some)>
            {move || {
                let Some(editor) = s.editor.get_untracked() else {
                    return ().into_any();
                };
                let (purchases, groups, categories, accounts) = data.get_value();
                let unit = editor.plan.currency.clone();
                let title = if editor.adding { "Add budget group" } else { "Edit budget group" };
                let month = month_label(&editor.plan.month);
                let step = Decimal::new(1, u32::from(unit.minor_unit)).to_string();
                let field = move |f: fn(&Editor) -> String| {
                    move || s.editor.with(|e| e.as_ref().map(f).unwrap_or_default())
                };
                let set = move |f: fn(&mut Editor, String)| {
                    move |ev: leptos::ev::Event| {
                        let v = event_target_value(&ev);
                        s.editor.update(|e| {
                            if let Some(e) = e {
                                f(e, v);
                            }
                        });
                    }
                };
                let name_taken = move || s.editor.with(|e| e.as_ref().is_some_and(Editor::name_taken));
                let can_save = move || {
                    s.editor.with(|e| {
                        e.as_ref().is_some_and(|e| e.valid_amount() && e.valid_ranking() && !e.name.trim().is_empty() && !e.name_taken())
                    })
                };
                let group_choices = groups
                    .into_iter()
                    .map(|name| {
                        let other = editor.assigned(Pick::SourceGroups, &name);
                        choice(Pick::SourceGroups, name.clone(), name, Vec::new(), other, true, s)
                    })
                    .collect_view();
                let category_choices = categories
                    .into_iter()
                    .map(|name| {
                        let other = editor.assigned(Pick::Categories, &name);
                        choice(Pick::Categories, name.clone(), name, Vec::new(), other, false, s)
                    })
                    .collect_view();
                let purchase_choices = if purchases.is_empty() {
                    view! { <p>"No purchases recorded for this month yet."</p> }.into_any()
                } else {
                    view! {
                        <div class="grid max-h-64 gap-2 overflow-y-auto">
                            {purchases
                                .into_iter()
                                .map(|p| {
                                    let other = editor.assigned(Pick::Purchases, &p.id);
                                    let hint = vec![p.occurred_on.clone(), money(p.amount, &unit)];
                                    choice(Pick::Purchases, p.id.clone(), p.description.clone(), hint, other, false, s)
                                })
                                .collect_view()}
                        </div>
                    }
                    .into_any()
                };
                let account_options = accounts
                    .into_iter()
                    .map(|(id, name)| {
                        let selected = id == editor.account_id;
                        view! { <option value=id selected=selected>{name}</option> }
                    })
                    .collect_view();
                let remove_button = (!editor.adding).then(|| {
                    view! {
                        <button
                            type="button"
                            class=button_class(Variant::Danger, Size::Md)
                            on:click=move |_| s.confirm_remove.set(true)
                        >
                            <Lucide icon=Icon::Trash2 size=14 />
                            " Remove"
                        </button>
                    }
                });
                view! {
                    <Card tone=CardTone::Muted class="my-4 sm:my-5">
                        <form
                            aria-label=title
                            on:submit=move |e| {
                                e.prevent_default();
                                if can_save() {
                                    s.save(false);
                                }
                            }
                        >
                            <div class=HEADER_ROW>
                                <h3 class=TITLE>{title}</h3>
                                <button
                                    type="button"
                                    aria-label="Close budget editor"
                                    class=button_class(Variant::Ghost, Size::Icon)
                                    disabled=move || s.busy.get()
                                    on:click=move |_| s.close()
                                >
                                    <Lucide icon=Icon::X size=18 />
                                </button>
                            </div>
                            <fieldset disabled=move || s.busy.get() class=FIELDSET>
                                <div class="my-4 grid gap-4 sm:grid-cols-[2fr_1fr_1fr]">
                                    <div class=FIELD>
                                        <label for="budget-group-name" class=FIELD_LABEL>"Name"</label>
                                        <input
                                            id="budget-group-name"
                                            class=CONTROL
                                            autofocus=true
                                            required=true
                                            maxlength="64"
                                            placeholder="e.g. Clothing"
                                            prop:value=field(|e| e.name.clone())
                                            on:input=set(|e, v| e.name = v)
                                        />
                                    </div>
                                    <div class=FIELD>
                                        <label for="budget-group-amount" class=FIELD_LABEL>
                                            {format!("Planned amount ({})", unit.code)}
                                        </label>
                                        <input
                                            id="budget-group-amount"
                                            class=CONTROL
                                            type="number"
                                            required=true
                                            min="0"
                                            step=step.clone()
                                            placeholder="0.00"
                                            node_ref={
                                                let node = NodeRef::<html::Input>::new();
                                                sync_value(node, field(|e| e.amount.clone()));
                                                node
                                            }
                                            on:input=set(|e, v| e.amount = v)
                                        />
                                    </div>
                                    <div class=FIELD>
                                        <label for="budget-group-account" class=FIELD_LABEL>"Account"</label>
                                        <div class=SELECT_WRAP>
                                            <select
                                                id="budget-group-account"
                                                class=cn([CONTROL, "appearance-none pr-9"])
                                                on:change=set(|e, v| e.account_id = v)
                                            >
                                                <option value="" selected=editor.account_id.is_empty()>"Choose account"</option>
                                                {account_options}
                                            </select>
                                            <span class=SELECT_CHEVRON>
                                                <Lucide icon=Icon::ChevronDown size=16 />
                                            </span>
                                        </div>
                                    </div>
                                </div>
                                                <div class="mb-4 grid gap-4 sm:grid-cols-2">
                                    <div class=FIELD>
                                        <label for="budget-group-importance" class=FIELD_LABEL>"Cut order"</label>
                                        <input
                                            id="budget-group-importance"
                                            class=CONTROL
                                            type="number"
                                            min="1"
                                            max="255"
                                            step="1"
                                            placeholder="Never cut"
                                            aria-describedby="budget-group-importance-hint"
                                            node_ref={
                                                let node = NodeRef::<html::Input>::new();
                                                sync_value(node, field(|e| e.importance.clone()));
                                                node
                                            }
                                            on:input=set(|e, v| e.importance = v)
                                        />
                                        <p id="budget-group-importance-hint" class=HINT>
                                            "Blank = never cut, 1 = protect most. Wishes cut the highest number first."
                                        </p>
                                    </div>
                                    <div class=FIELD>
                                        <label for="budget-group-floor" class=FIELD_LABEL>
                                            {format!("Lowest ({})", unit.code)}
                                        </label>
                                        <input
                                            id="budget-group-floor"
                                            class=CONTROL
                                            type="number"
                                            min="0"
                                            step=step
                                            placeholder="0.00"
                                            aria-describedby="budget-group-floor-hint"
                                            node_ref={
                                                let node = NodeRef::<html::Input>::new();
                                                sync_value(node, field(|e| e.floor.clone()));
                                                node
                                            }
                                            on:input=set(|e, v| e.floor = v)
                                        />
                                        <p id="budget-group-floor-hint" class=HINT>
                                            "A wish never cuts this group below this amount."
                                        </p>
                                    </div>
                                </div>
                                <Show when=name_taken>
                                    <p role="alert" class=ERROR_LINE>"That name is already used this month."</p>
                                </Show>
                                <span class="text-sm">"Include spending from"</span>
                                <Help text="Bills stay under Fixed expenses." />
                                <div class=CHOICE_GRID>{group_choices}</div>
                                <Disclosure class=SUBSECTION summary="Choose individual categories">
                                    <Help text="A selected category uses this budget instead of its broader group." />
                                    <div class=CHOICE_GRID>{category_choices}</div>
                                </Disclosure>
                                <Disclosure class=SUBSECTION summary="Choose specific purchases">
                                    <Help text="Selected purchases use this budget instead of their category's budget." />
                                    {purchase_choices}
                                </Disclosure>
                                <div class="mt-5 flex flex-col items-start justify-between gap-3 border-t border-border pt-4 sm:flex-row sm:items-center">
                                    <small class=HINT>{format!("For {month} only.")}</small>
                                    <div class="flex flex-wrap items-center gap-1.5 sm:gap-3">
                                        {remove_button}
                                        <button type="button" class=button_class(Variant::Secondary, Size::Md) on:click=move |_| s.close()>
                                            "Cancel"
                                        </button>
                                        <button type="submit" class=button_class(Variant::Primary, Size::Md) disabled=move || !can_save()>
                                            {move || if s.busy.get() { "Saving…" } else { "Save group" }}
                                        </button>
                                    </div>
                                </div>
                                <Show when=move || s.confirm_remove.get()>
                                    <div class="mt-3.5 flex flex-wrap items-center gap-2 text-sm">
                                        <span>"Remove this group? Its purchases will remain in your spending."</span>
                                        <button type="button" class=button_class(Variant::Danger, Size::Sm) on:click=move |_| s.save(true)>
                                            "Remove group"
                                        </button>
                                        <button
                                            type="button"
                                            class=button_class(Variant::Secondary, Size::Sm)
                                            on:click=move |_| s.confirm_remove.set(false)
                                        >
                                            "Keep group"
                                        </button>
                                    </div>
                                </Show>
                            </fieldset>
                        </form>
                    </Card>
                }
                .into_any()
            }}
        </Show>
    }
}
