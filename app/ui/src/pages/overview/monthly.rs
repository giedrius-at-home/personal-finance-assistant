//! This and next month's plan per currency (`owner-monthly-overview.tsx`).

use leptos::ev;
use leptos::prelude::*;
use rust_decimal::Decimal;
use this_is_giedrius_types::report::allocation::{
    CurrencyAllocation, MonthlyAllocation, spare_split, wish_shares,
};
use this_is_giedrius_types::report::closure::MoneyPlan;
use this_is_giedrius_types::report::trends::SpendingForecast;
use this_is_giedrius_types::report::{Currency, Dashboard};

use crate::ds::charts::{BudgetBar, fmt};
use crate::ds::{
    Card, CardTitle, CardTone, EmptyState, Eyebrow, Facts, Heading, Icon, Lucide, Money, Size,
    TABLE, TABLE_CONTAINER, TCELL, TH, TROW, Variant, button_class, cn, money,
};
use crate::pages::{f, with_report};
use crate::{SpendingSection, Tab, state};

use super::{month_name, remaining_days};
use crate::ds::patterns::{
    ADDENDUM, CARD_HEADER, EMPTY_COMPACT, FIGURE, HEADLINE_FIGURE, ITEM_TITLE, LEGEND_ITEM,
    NUM_HINT, REPEAT_STACK, SIDE_FACTS, SMALL, SPLIT_ROW, SWATCH, TITLE,
};

/// The `overview.spendable` panel: this month's spendable money and next
/// month's salary plan, per currency.
#[component]
pub fn OwnerMonthlyOverview() -> impl IntoView {
    with_report(|report| {
        let Some(allocation) = report
            .monthly_allocation
            .as_ref()
            .filter(|a| !a.currencies.is_empty())
        else {
            return view! {
                <Card tone=CardTone::Muted class="mt-3.5 flex items-center gap-3">
                    <Lucide icon=Icon::ShieldCheck size=20 class="text-fg-muted" />
                    <div>
                        <h2 class=TITLE>"Monthly plan is waiting for account data."</h2>
                        <p class="mt-1 text-xs text-fg-muted">"Refresh the banks and add at least one spending group limit."</p>
                    </div>
                </Card>
            }
            .into_any();
        };
        let blocks = allocation
            .currencies
            .iter()
            .map(|a| {
                let plan = report
                    .money_plan
                    .clone()
                    .filter(|p| p.currency.code == a.currency.code);
                view! {
                    <CurrencyOverview
                        allocation=a.clone()
                        plan=plan
                    />
                }
            })
            .collect_view();
        view! { <div class=REPEAT_STACK>{blocks}</div> }.into_any()
    })
}

/// "Spendable €X" for each currency, as the panel's headlines show it, in
/// words: "Spendable €X and $Y".
pub fn spendable_summary(report: &Dashboard) -> Option<String> {
    let parts: Vec<String> = report
        .monthly_allocation
        .as_ref()?
        .currencies
        .iter()
        .map(spendable)
        .collect();
    (!parts.is_empty()).then(|| format!("Spendable {}", parts.join(" and ")))
}

/// The spendable headline: never negative; the breakdown still shows the gap.
fn spendable(a: &CurrencyAllocation) -> String {
    money(a.current_wiggle_room.max(Decimal::ZERO), &a.currency)
}

/// The allocation the heading panel shows: only while there is no monthly budget.
pub fn heading_allocation(report: &Dashboard) -> Option<&MonthlyAllocation> {
    report
        .monthly_allocation
        .as_ref()
        .filter(|a| !a.currencies.is_empty() && report.monthly_budgets.is_empty())
}

/// The `overview.heading` panel: the variable spending forecast per
/// currency, only while there is no monthly budget to show it.
#[component]
pub fn MonthHeading() -> impl IntoView {
    with_report(|report| {
        let allocation = heading_allocation(report)?;
        let cards = allocation
            .currencies
            .iter()
            .map(|a| {
                let forecasts: Vec<SpendingForecast> = report
                    .spending_forecasts
                    .iter()
                    .filter(|f| f.currency.code == a.currency.code)
                    .cloned()
                    .collect();
                view! {
                    <CurrencyHeading
                        allocation=a.clone()
                        forecasts=forecasts
                        through_date=allocation.through_date.clone()
                    />
                }
            })
            .collect_view();
        Some(view! { <div class=REPEAT_STACK>{cards}</div> })
    })
}

/// The hover/focus tooltip behind the spendable headline.
#[component]
fn BankBalanceBreakdown(allocation: CurrencyAllocation) -> impl IntoView {
    let open = RwSignal::new(false);
    let unit = allocation.currency.clone();
    let m = move |v: Decimal| money(v, &unit);
    let headline = spendable(&allocation);
    let lines: Vec<(&str, Decimal, bool)> = vec![
        ("Included bank balances", allocation.bank_balance, false),
        ("Protected savings", allocation.protected_savings, true),
        ("Salary set aside", allocation.salary_reserved, true),
        ("Before commitments", allocation.current_month_funds, false),
        ("Remaining bills", allocation.current_fixed_remaining, true),
        (
            "Plans, including reservations",
            allocation.current_plans_remaining,
            true,
        ),
        (
            "Remaining group budgets",
            allocation.current_groups_remaining,
            true,
        ),
    ];
    let lines: Vec<(String, String)> = lines
        .into_iter()
        .map(|(label, value, deducted)| {
            (
                label.to_owned(),
                format!(
                    "{}{}",
                    if deducted && !value.is_zero() {
                        "− "
                    } else {
                        ""
                    },
                    m(value)
                ),
            )
        })
        .collect();
    let banks: Vec<(String, bool, String, String, String)> = allocation
        .banks
        .iter()
        .map(|b| {
            (
                b.name.clone(),
                b.included,
                m(b.booked),
                m(b.reserved),
                m(b.available),
            )
        })
        .collect();
    let id = format!("bank-breakdown-{}", allocation.currency.code);
    let tooltip = StoredValue::new((lines, banks, headline.clone(), id.clone()));
    view! {
        <div
            class="relative w-fit"
            on:mouseenter=move |_| open.set(true)
            on:mouseleave=move |e: ev::MouseEvent| {
                let inside = document()
                    .active_element()
                    .zip(e.current_target())
                    .is_some_and(|(active, target)| {
                        use wasm_bindgen::JsCast;
                        target.dyn_into::<web_sys::Node>().is_ok_and(|n| n.contains(Some(&active)))
                    });
                if !inside {
                    open.set(false);
                }
            }
            on:focusout=move |e: ev::FocusEvent| {
                use wasm_bindgen::JsCast;
                let still_inside = e
                    .current_target()
                    .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
                    .zip(e.related_target().and_then(|t| t.dyn_into::<web_sys::Node>().ok()))
                    .is_some_and(|(container, next)| container.contains(Some(&next)));
                if !still_inside {
                    open.set(false);
                }
            }
            on:keydown=move |e: ev::KeyboardEvent| {
                if e.key() == "Escape" {
                    open.set(false);
                }
            }
        >
            <h2 class="mt-1 text-2xl font-semibold tracking-tight sm:text-display">
                <button
                    type="button"
                    class=cn([button_class(Variant::Plain, Size::Inline).as_str(), "text-left focus-visible:outline-offset-4"])
                    aria-label=format!("Spendable {headline}. Show bank balance breakdown")
                    aria-expanded=move || open.get().to_string()
                    aria-describedby=move || open.get().then(|| id.clone())
                    on:focus=move |_| open.set(true)
                    on:click=move |_| open.set(true)
                >
                    <span class="tabular-nums">{headline.clone()}</span>
                    <Lucide icon=Icon::Info size=15 class="text-fg-muted" />
                </button>
            </h2>
            <Show when=move || open.get()>
                {move || {
                    let (lines, banks, headline, tip_id) = tooltip.get_value();
                    view! {
                        <div
                            id=tip_id
                            role="tooltip"
                            class="absolute left-0 top-full z-30 mt-2 max-h-[75vh] w-[min(570px,calc(100vw-7.5rem))] overflow-auto rounded-lg border border-border bg-card-strong p-3 text-left text-xs font-normal tracking-normal text-fg shadow-pop"
                        >
                            <strong class=ITEM_TITLE>"Bank balance breakdown"</strong>
                            <small class="mb-3 mt-0.5 block text-fg-muted">"Recorded balances, with reservations shown separately"</small>
                            {if banks.is_empty() {
                                view! { <p class="text-fg-muted">"Account breakdown unavailable. Refresh the report."</p> }.into_any()
                            } else {
                                view! {
                                    <table class=cn([TABLE, "text-xs"]) data-density="sm">
                                        <thead>
                                            <tr>
                                                <th class=cn([TH, "text-left px-1.5"])>"Bank"</th>
                                                <th class=cn([TH, "text-right tabular-nums px-1.5"])>"Booked"</th>
                                                <th class=cn([TH, "text-right tabular-nums px-1.5"])>"Reserved"</th>
                                                <th class=cn([TH, "text-right tabular-nums px-1.5"])>"Available"</th>
                                            </tr>
                                        </thead>
                                        <tbody>
                                            {banks
                                                .into_iter()
                                                .map(|(name, included, booked, reserved, available)| {
                                                    let cell = cn([TCELL, "text-right tabular-nums whitespace-nowrap px-1.5"]);
                                                    view! {
                                                        <tr class=cn([TROW, if included { "" } else { "text-fg-muted" }])>
                                                            <th scope="row" class="px-1.5 py-1.5 text-left align-top font-medium">
                                                                {name}
                                                                {(!included).then(|| view! { <small class="block font-normal text-fg-muted">"Excluded from total"</small> })}
                                                            </th>
                                                            <td class=cell.clone()>{booked}</td>
                                                            <td class=cell.clone()>{reserved}</td>
                                                            <td class=cell>{available}</td>
                                                        </tr>
                                                    }
                                                })
                                                .collect_view()}
                                        </tbody>
                                    </table>
                                }
                                .into_any()
                            }}
                            <dl class="mt-3.5 grid gap-1.5">
                                {lines
                                    .into_iter()
                                    .map(|(label, value)| {
                                        view! {
                                            <div class=SPLIT_ROW>
                                                <dt>{label}</dt>
                                                <dd class=FIGURE>{value}</dd>
                                            </div>
                                        }
                                    })
                                    .collect_view()}
                                <div class="flex justify-between gap-4 border-t border-line pt-2 font-semibold">
                                    <dt>"Spendable"</dt>
                                    <dd class=FIGURE>{headline}</dd>
                                </div>
                            </dl>
                        </div>
                    }
                }}
            </Show>
        </div>
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Fixed,
    Groups,
    Goals,
    Plans,
    Free,
}

impl Part {
    fn fill(self) -> &'static str {
        match self {
            Self::Fixed => "bg-chart-fixed",
            Self::Groups => "bg-chart-1",
            Self::Goals => "bg-chart-6",
            Self::Plans => "bg-chart-5",
            Self::Free => "bg-chart-free",
        }
    }
}

/// `toFixed(2)` of a value the site parsed with `Number`.
fn fixed2(value: Decimal) -> Decimal {
    value.round_dp(2)
}

fn allocation_bar(total: Decimal, parts: &[(String, Decimal, Part)], unit: &Currency) -> AnyView {
    let sum: Decimal = parts.iter().map(|p| p.1).sum();
    let scale = f(total.max(sum).max(Decimal::ONE));
    let label = parts
        .iter()
        .map(|(l, v, _)| format!("{l} {}", money(*v, unit)))
        .collect::<Vec<_>>()
        .join(", ");
    let pieces = parts
        .iter()
        .filter(|p| p.1 > Decimal::ZERO)
        .map(|(l, v, tone)| {
            let width = (f(*v) / scale * 100.0).clamp(0.0, 100.0);
            view! {
                <i
                    class=cn(["block h-full min-w-0.5 border-r-2 border-card-strong last:border-r-0", tone.fill()])
                    style:width=format!("{width}%")
                    title=format!("{l}: {}", money(*v, unit))
                ></i>
            }
        })
        .collect_view();
    view! {
        <div role="img" class="mb-3 mt-4 flex h-3 w-full overflow-hidden rounded-pill bg-soft" aria-label=label>
            {pieces}
        </div>
    }
    .into_any()
}

fn allocation_legend(parts: &[(String, Decimal, Part)], unit: &Currency) -> AnyView {
    let rows = parts
        .iter()
        .map(|(label, value, tone)| {
            let value = fixed2(*value);
            view! {
                <span
                    tabindex="0"
                    aria-label=format!("{label}: {}", money(value, unit))
                    class="grid min-w-0 grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-2 rounded-sm text-xs text-fg-muted focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
                >
                    <i aria-hidden="true" class=cn([SWATCH, tone.fill()])></i>
                    <b class="truncate font-normal">{label.clone()}</b>
                    <Money value=value unit=unit.clone() neutral=true class="truncate font-medium text-fg" />
                </span>
            }
        })
        .collect_view();
    view! { <div class="grid grid-cols-1 gap-x-3 gap-y-1.5 sm:grid-cols-2">{rows}</div> }.into_any()
}

fn allocation_result(label: &str, value: Decimal, unit: &Currency, negative: bool) -> AnyView {
    view! {
        <div class="mt-3 flex items-baseline justify-between gap-4 border-t border-line pt-3 text-sm text-fg-muted">
            <span>{label.to_owned()}</span>
            <strong class=cn([
                HEADLINE_FIGURE,
                if negative { "text-over-fg" } else { "text-positive-fg" },
            ])>{money(value, unit)}</strong>
        </div>
    }
    .into_any()
}

fn forecast_row(
    forecast: SpendingForecast,
    allocation: &CurrencyAllocation,
    remaining_days: u32,
) -> AnyView {
    let limit = allocation
        .groups
        .iter()
        .find(|g| g.group == forecast.group)
        .map_or(Decimal::ZERO, |g| g.limit);
    let unit = forecast.currency.clone();
    let has_limit = limit > Decimal::ZERO;
    let over = has_limit && forecast.expected > limit;
    let daily_room = if has_limit {
        ((limit - forecast.spent).max(Decimal::ZERO) / Decimal::from(remaining_days.max(1)))
            .round_dp(2)
    } else {
        Decimal::ZERO
    };
    let bar_unit = unit.clone();
    let bar = if has_limit {
        view! {
            <BudgetBar
                label=format!("{} spending", forecast.group)
                spent=f(forecast.spent)
                limit=f(limit)
                forecast=f(forecast.expected)
                format=fmt(move |n| money(Decimal::try_from(n).unwrap_or_default(), &bar_unit))
                hide_label=true
            />
        }
        .into_any()
    } else {
        view! {
            <p class=cn([NUM_HINT, "flex items-baseline justify-between gap-3"])>
                <span>{format!("Spent {}", money(forecast.spent, &unit))}</span>
                <span>{format!("Forecast {}", money(forecast.expected, &unit))}</span>
            </p>
        }
        .into_any()
    };
    let action = if has_limit {
        view! {
            <strong class=cn([ITEM_TITLE, if over { "text-over-fg" } else { "" }])>
                {if over { "Slow down" } else { "On track" }}
            </strong>
            <small class=SMALL>{format!("A day {}", money(daily_room, &unit))}</small>
        }
        .into_any()
    } else {
        view! {
            <strong class=ITEM_TITLE>"No limit"</strong>
            <small class=SMALL>"Set in Spending"</small>
        }
        .into_any()
    };
    view! {
        <tr class=cn([TROW, "align-middle"])>
            <th scope="row" class="px-2 py-2.5 text-left align-middle">
                <strong class=ITEM_TITLE>{forecast.group.clone()}</strong>
            </th>
            <td class=cn([TCELL, "hidden align-middle md:table-cell"])>{bar}</td>
            <td class=cn([TCELL, "align-middle"])>
                <strong class="block text-sm font-semibold tabular-nums">{money(forecast.expected, &unit)}</strong>
                <small class="block text-xs tabular-nums text-fg-muted">
                    {format!("{}–{}", money(forecast.lower, &unit), money(forecast.upper, &unit))}
                </small>
            </td>
            <td class=cn([TCELL, "hidden align-middle sm:table-cell"])>{action}</td>
        </tr>
    }
    .into_any()
}

#[component]
fn CurrencyOverview(
    allocation: CurrencyAllocation,
    /// Where the money should go now, in this currency.
    plan: Option<MoneyPlan>,
) -> impl IntoView {
    let app = state();
    let a = &allocation;
    let unit = a.currency.clone();
    let zero = Decimal::ZERO;
    let current_total = a.current_month_funds.max(zero);
    let next_total = a.next_planned_funds.max(zero);
    let next_funded = next_total > zero;
    let next_negative = next_funded && a.next_shortfall > zero;

    // The month's money is the spending accounts plus the savings account;
    // what the wishes already saved is spoken for, like a bill.
    let wish_savings = plan.as_ref().and_then(|p| p.savings.clone());
    let saved_for_wishes = wish_savings.as_ref().map_or(zero, |s| s.must_keep);
    let savings_balance = wish_savings.as_ref().map_or(zero, |s| s.balance);
    let wiggle_room = a.current_wiggle_room + savings_balance - saved_for_wishes;
    // Room is not free until next month's plan is paid for (only once the
    // salary funding next month is known) and the wishes are saved for.
    let wishes_open = wish_savings.as_ref().map_or(zero, |s| s.wishes_open);
    let (carried, wishes_now, wiggle_room) = spare_split(
        wiggle_room,
        if next_negative {
            a.next_shortfall
        } else {
            zero
        },
        wishes_open,
    );
    let next_shortfall = a.next_shortfall - carried;
    let next_negative = next_negative && next_shortfall > zero;
    let current_total = (current_total + savings_balance).max(zero);
    let mut current_parts = vec![("Bills".to_owned(), a.current_fixed_remaining, Part::Fixed)];
    current_parts.extend(
        a.groups
            .iter()
            .map(|g| (g.group.clone(), g.remaining, Part::Groups)),
    );
    current_parts.push(("Plans".into(), a.current_plans_remaining, Part::Goals));
    if saved_for_wishes > zero {
        current_parts.push(("Saved for wishes".into(), saved_for_wishes, Part::Plans));
    }
    if carried > zero {
        let label = format!("Held for {}", month_name(&a.funded_month));
        current_parts.push((label, carried, Part::Plans));
    }
    if wishes_now > zero {
        current_parts.push(("To wishes".into(), wishes_now, Part::Plans));
    }
    current_parts.push(("Wiggle room".into(), wiggle_room.max(zero), Part::Free));
    // Which wish the money is for: what each already holds, and what this
    // month's spare money adds, in the order the wishes are served.
    let needs = wish_savings
        .as_ref()
        .map(|s| s.wishes_needs.clone())
        .unwrap_or_default();
    let wish_list = |title: String, rows: Vec<(String, Decimal)>| {
        (!rows.is_empty()).then(|| {
            let rows = rows
                .into_iter()
                .map(|(name, amount)| (name, money(amount, &unit)))
                .collect();
            view! {
                <div class="grid min-w-0 content-start gap-1.5">
                    <span class="text-eyebrow font-bold uppercase tracking-eyebrow text-fg-muted">{title}</span>
                    <Facts rows=rows />
                </div>
            }
        })
    };
    let saved_rows = wish_list(
        "Saved for wishes".to_owned(),
        wish_savings
            .as_ref()
            .map(|s| s.wishes.clone())
            .unwrap_or_default(),
    );
    let now_rows = wish_list(
        "To wishes this month".to_owned(),
        wish_shares(wishes_now, zero, &needs),
    );
    let wish_rows = (saved_rows.is_some() || now_rows.is_some()).then(|| {
        view! {
            <div class="mt-3 grid gap-x-8 gap-y-3 border-t border-line pt-3 sm:grid-cols-2">
                {saved_rows}
                {now_rows}
            </div>
        }
    });

    let mut next_parts = vec![("Bills".to_owned(), a.next_fixed, Part::Fixed)];
    if a.next_group_rows.is_empty() {
        next_parts.extend(
            a.groups
                .iter()
                .map(|g| (g.group.clone(), g.limit, Part::Groups)),
        );
    } else {
        next_parts.extend(
            a.next_group_rows
                .iter()
                .map(|g| (g.group.clone(), g.remaining, Part::Groups)),
        );
    }
    if a.next_goals > zero {
        next_parts.push(("Savings goals".into(), a.next_goals, Part::Goals));
    }
    next_parts.push(("Other plans".into(), a.next_plans, Part::Plans));
    // What the plan leaves goes to the wishes still to save for, then savings.
    // Less what this month already sends them.
    let to_wishes = a.next_wiggle_room.min(wishes_open - wishes_now).max(zero);
    if to_wishes > zero {
        next_parts.push(("To wishes".into(), to_wishes, Part::Plans));
    }
    next_parts.push((
        "To savings".into(),
        a.next_wiggle_room - to_wishes,
        Part::Free,
    ));
    let next_wish_rows = wish_list(
        format!("To wishes in {}", month_name(&a.funded_month)),
        wish_shares(to_wishes, wishes_now, &needs),
    )
    .map(|rows| view! { <div class=ADDENDUM>{rows}</div> });

    let expected_note = (a.current_expected_income > zero).then(|| {
        view! {
            <Facts
                class=ADDENDUM
                rows=vec![
                    ("Expected extra income".to_owned(), money(a.current_expected_income, &unit)),
                    ("Wiggle room with it".to_owned(), money(a.current_planned_wiggle_room, &unit)),
                ]
            />
        }
    });
    let next_label = if !next_funded {
        "Planned before salary"
    } else if next_shortfall > zero {
        "Plan shortfall"
    } else if carried > zero {
        "Covered from this month"
    } else {
        "Left after the plan"
    };
    let next_value = if !next_funded || next_shortfall > zero {
        next_shortfall
    } else if carried > zero {
        carried
    } else {
        a.next_wiggle_room
    };

    let section_label = format!("{} monthly plan", unit.code);
    let this_month = format!("SPENDABLE IN {}", month_name(&a.current_month));
    let funds = format!("{} FROM SALARY", month_name(&a.funded_month).to_uppercase());
    let bank_facts = vec![
        ("Bank".to_owned(), money(a.bank_balance, &unit)),
        ("Savings".to_owned(), deduct(a.protected_savings, &unit)),
        (
            "Salary set aside".to_owned(),
            deduct(a.salary_reserved, &unit),
        ),
    ];
    let next_funds = money(a.next_planned_funds, &unit);
    let next_facts = vec![
        (
            "Salary".to_owned(),
            money(a.next_planned_funds - a.next_expected_income, &unit),
        ),
        (
            "Expected extra income".to_owned(),
            money(a.next_expected_income, &unit),
        ),
    ];
    let current_bar = allocation_bar(current_total, &current_parts, &unit);
    let current_legend = allocation_legend(&current_parts, &unit);
    let current_result = allocation_result(
        if wiggle_room < zero {
            "Short"
        } else {
            "Wiggle room"
        },
        wiggle_room.abs(),
        &unit,
        wiggle_room < zero,
    );
    let next_bar = allocation_bar(next_total, &next_parts, &unit);
    let next_legend = allocation_legend(&next_parts, &unit);
    let next_result = allocation_result(next_label, next_value, &unit, next_negative);
    let breakdown = view! { <BankBalanceBreakdown allocation=allocation.clone() /> }.into_any();

    view! {
        <section class="flex flex-col gap-5 text-fg" aria-label=section_label>
            <div class="grid grid-cols-1 gap-x-12 gap-y-8 md:grid-cols-2">
                <Card class="min-w-0">
                    <header class=CARD_HEADER>
                        <div class="min-w-0">
                            <Eyebrow level=Heading::P>{this_month}</Eyebrow>
                            {breakdown}
                        </div>
                        <Facts rows=bank_facts class=SIDE_FACTS />
                    </header>
                    {current_bar}
                    {current_legend}
                    {wish_rows}
                    {current_result}
                    {expected_note}
                </Card>
                <Card class="min-w-0">
                    <header class=CARD_HEADER>
                        <div class="min-w-0">
                            <Eyebrow level=Heading::P>{funds}</Eyebrow>
                            <h2 class="mt-1 text-2xl font-semibold tracking-tight tabular-nums sm:text-display">
                                {next_funds}
                            </h2>
                        </div>
                        <Facts rows=next_facts class=SIDE_FACTS />
                        <button
                            type="button"
                            class=cn([button_class(Variant::Ghost, Size::Sm).as_str(), "shrink-0 text-accent"])
                            on:click=move |_| app.go(Tab::Plan)
                        >
                            "Edit plan "
                            <Lucide icon=Icon::ArrowRight size=14 />
                        </button>
                    </header>
                    {next_bar}
                    {next_legend}
                    {next_wish_rows}
                    {next_result}
                </Card>
            </div>
        </section>
    }
}

/// Where each spending group is heading by month end, in one currency.
#[component]
fn CurrencyHeading(
    allocation: CurrencyAllocation,
    forecasts: Vec<SpendingForecast>,
    through_date: String,
) -> impl IntoView {
    let app = state();
    let a = &allocation;
    let zero = Decimal::ZERO;
    let remaining = remaining_days(&through_date);
    let limit_of = |group: &str| {
        a.groups
            .iter()
            .find(|g| g.group == group)
            .map_or(zero, |g| g.limit)
    };
    let mut ordered = forecasts;
    ordered.sort_by(|l, r| {
        let (ll, rl) = (limit_of(&l.group), limit_of(&r.group));
        if (ll > zero) != (rl > zero) {
            return if rl > zero {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Less
            };
        }
        let lr = l.expected / ll.max(Decimal::ONE);
        let rr = r.expected / rl.max(Decimal::ONE);
        rr.cmp(&lr)
    });

    let table = if ordered.is_empty() {
        view! {
                <EmptyState class=EMPTY_COMPACT icon=Icon::TrendingDown title="Add group limits to see month-end forecasts." />
            }
            .into_any()
    } else {
        let rows = ordered
            .into_iter()
            .map(|fc| forecast_row(fc, &allocation, remaining))
            .collect_view();
        view! {
                <div aria-label="Variable spending forecast" tabindex="0" class=cn([TABLE_CONTAINER, "mt-3 max-h-96 overflow-y-auto"])>
                    <table class=cn([TABLE, "table-fixed"])>
                        <thead>
                            <tr>
                                <th class=cn([TH, "text-left w-[45%] sm:w-[34%] md:w-[18%]"])>"Group"</th>
                                <th class=cn([TH, "text-left hidden w-[42%] md:table-cell"])>"Spent, forecast and limit"</th>
                                <th class=cn([TH, "text-left w-[55%] sm:w-[33%] md:w-[20%]"])>"Month end"</th>
                                <th class=cn([TH, "text-left hidden w-[33%] sm:table-cell md:w-[20%]"])>"Action"</th>
                            </tr>
                        </thead>
                        <tbody>{rows}</tbody>
                    </table>
                </div>
            }
            .into_any()
    };
    view! {
        <Card class="min-w-0">
            <header class="flex flex-wrap items-start justify-between gap-x-4 gap-y-1">
                <div class="min-w-0">
                    <Eyebrow level=Heading::P>"VARIABLE SPENDING FORECAST"</Eyebrow>
                    <CardTitle level=Heading::H2 class="mt-1">"Where this month is heading"</CardTitle>
                </div>
                <button
                    type="button"
                    class=cn([button_class(Variant::Ghost, Size::Sm).as_str(), "shrink-0 text-accent"])
                    on:click=move |_| app.go_spending(SpendingSection::PlanPatterns)
                >
                    "Adjust limits "
                    <Lucide icon=Icon::ArrowRight size=14 />
                </button>
            </header>
            {table}
            <footer class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-fg-muted">
                <span class=LEGEND_ITEM tabindex="0" aria-label="Spent">
                    <i aria-hidden="true" class="h-1.5 w-2.5 rounded-pill bg-chart-1"></i>
                    <b class="font-normal">"spent"</b>
                </span>
                <span class=LEGEND_ITEM tabindex="0" aria-label="Forecast">
                    <i aria-hidden="true" class="h-1.5 w-2.5 rounded-pill bg-chart-1/30"></i>
                    <b class="font-normal">"forecast"</b>
                </span>
                <span class=LEGEND_ITEM tabindex="0" aria-label="Limit">
                    <i aria-hidden="true" class="h-2.5 w-0.5 rounded-pill bg-chart-limit"></i>
                    <b class="font-normal">"limit"</b>
                </span>
                <small class="ml-auto text-xs">{format!("Days left {remaining}")}</small>
            </footer>
        </Card>
    }
}

/// `− €5.00` taken off a total; zero has no sign.
fn deduct(value: Decimal, unit: &Currency) -> String {
    if value.is_zero() {
        money(value, unit)
    } else {
        format!("\u{2212} {}", money(value, unit))
    }
}
