//! Monthly budget plans against actual spending (Python domain/monthly_budget.py).
//!
//! Envelopes sit on top of the unchanged categories: a purchase belongs to the
//! group that names it, else its category, else its reviewed spending group.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::Zoned;
use jiff::civil::Date;
use rust_decimal::Decimal;
use this_is_giedrius_types::gateway::{BudgetGroup, BudgetPlan, Direction, GroupMapping};
use this_is_giedrius_types::report::Currency;
use this_is_giedrius_types::report::budget::{
    BudgetCategory, BudgetPurchase, BudgetRow, MonthlyBudget,
};
use this_is_giedrius_types::report::closure::PredictedBill;
use this_is_giedrius_types::report::plans::{PlanStatus, PlannedPaymentView};
use this_is_giedrius_types::report::subscriptions::SubscriptionReport;

use crate::Ctx;
use crate::closure::day_of;
use crate::events::{self, EventClaim};
use crate::groups::{
    SUBSCRIPTIONS, fixed_category_names, fixed_transaction_ids, group_index, is_recurring_debit,
    predicted_category_names, without_settlements,
};
use crate::model::{Kind, Tx};
use crate::outlook::days_between;
use crate::period::{PeriodResolver, plan_month, shift_month};
use crate::personal::apply_personal_spending;
use crate::plans::net_spending_transactions;
use this_is_giedrius_types::report::events::{EventSpend, EventTransaction};

/// The months a budget's history covers: five before it and the month itself.
pub(crate) const HISTORY_MONTHS: i32 = 6;

/// The spending every budget reads: bulk-payment settlements removed, linked
/// reimbursements netted, then owner-marked shared spending applied (the
/// dashboard's `spending_transactions`).
pub fn spending_transactions(ctx: &Ctx, payments: &[PlannedPaymentView]) -> Vec<Tx> {
    let settled = without_settlements(&ctx.snap.transactions, &ctx.snap.details);
    let netted = net_spending_transactions(&settled, payments);
    apply_personal_spending(netted, &ctx.snap.details)
}

/// Transactions the budget counts as fixed spending (Python `budget_fixed_ids`).
pub fn budget_fixed_ids(ctx: &Ctx, spending: &[Tx]) -> HashSet<String> {
    let snap = ctx.snap;
    let mut categories =
        fixed_category_names(&snap.bills, &snap.group_mappings, &snap.subscription_rules);
    categories.extend(predicted_category_names(
        &snap.settings.predicted_bill_categories,
    ));
    fixed_transaction_ids(spending, &categories)
}

fn group(id: &str, name: &str, amount: i64, source_groups: &[&str]) -> BudgetGroup {
    BudgetGroup {
        id: id.to_owned(),
        name: name.to_owned(),
        amount: Decimal::from(amount),
        source_groups: source_groups.iter().map(|g| (*g).to_owned()).collect(),
        categories: Vec::new(),
        transaction_ids: Vec::new(),
        account_id: None,
        importance: None,
        floor: None,
    }
}

/// The plan of a month the owner never planned: groceries and food out in
/// euros, nothing in other currencies.
pub fn default_budget(month: Date, currency: &Currency) -> BudgetPlan {
    let groups = if currency.code == "EUR" {
        vec![
            group("groceries", "Groceries", 300, &["Groceries"]),
            group(
                "food-out",
                "Food & drinks out",
                100,
                &[
                    "Coffee",
                    "Drinks",
                    "Eating out",
                    "Takeaway",
                    "Delivery",
                    "Snacks",
                ],
            ),
        ]
    } else {
        Vec::new()
    };
    BudgetPlan {
        month: month.to_string(),
        currency: currency.clone(),
        revision: 0,
        groups,
    }
}

/// The plan a month runs on: its own saved plan, else the latest earlier
/// saved plan of the currency carried over (unsaved, revision 0), else the
/// default. A budget the owner set once stays until they change it.
pub fn plan_for(saved: &[BudgetPlan], month: Date, currency: &Currency) -> BudgetPlan {
    let earlier = saved
        .iter()
        .filter(|p| p.currency == *currency)
        .filter_map(|p| Some((day_of(&p.month)?, p)))
        .filter(|(on, _)| *on <= month)
        .max_by_key(|(on, _)| *on);
    match earlier {
        Some((on, plan)) if on == month => plan.clone(),
        Some((_, plan)) => BudgetPlan {
            month: month.to_string(),
            revision: 0,
            ..plan.clone()
        },
        None => default_budget(month, currency),
    }
}

/// The plan group a purchase counts in: an explicit purchase overrides its
/// category, which overrides a broad spending group.
pub fn budget_owner<'p>(
    groups: &'p [BudgetGroup],
    category: Option<&str>,
    source_group: Option<&str>,
    transaction_id: Option<&str>,
) -> Option<&'p str> {
    let find = |pick: &dyn Fn(&BudgetGroup) -> bool| {
        groups.iter().find(|g| pick(g)).map(|g| g.id.as_str())
    };
    transaction_id
        .and_then(|id| find(&|g| g.transaction_ids.iter().any(|t| t == id)))
        .or_else(|| category.and_then(|c| find(&|g| g.categories.iter().any(|x| x == c))))
        .or_else(|| source_group.and_then(|s| find(&|g| g.source_groups.iter().any(|x| x == s))))
}

/// What every month's budget of one build shares.
#[derive(Clone, Copy, Debug)]
pub struct BudgetInputs<'a> {
    pub transactions: &'a [Tx],
    pub mappings: &'a [GroupMapping],
    /// The build moment in the owner's time zone; later bookings are ignored.
    pub now: &'a Zoned,
    pub fixed_ids: &'a HashSet<String>,
    pub payments: &'a [PlannedPaymentView],
    /// Closure-aware months; calendar months of the effective date without it.
    pub resolver: Option<&'a PeriodResolver>,
    /// The running budget month; today's calendar month without it.
    pub current_month: Option<Date>,
    /// The events, which own the spending of their days.
    pub events: &'a [EventClaim],
}

/// Groups that are money moved, not spent: never an event's.
const MOVED_GROUPS: [&str; 2] = ["Transfers", "Investments"];
/// Label of what the groups handed an event, on the event's row.
pub const USUAL_DAYS: &str = "Usual those days";

/// Which budget row a purchase counts in, shared by the budget and the
/// adjustments pass.
#[derive(Debug)]
pub struct Ownership<'a> {
    groups: &'a [BudgetGroup],
    mapping: HashMap<&'a str, Option<&'a str>>,
    fixed_ids: &'a HashSet<String>,
    /// A paid reimbursement counts where the purchase it pays back counts.
    reimbursement_origins: HashMap<&'a str, &'a str>,
    paid_ids: HashSet<&'a str>,
    events: &'a [EventClaim],
}

impl<'a> Ownership<'a> {
    pub fn new(plan: &'a BudgetPlan, inputs: &BudgetInputs<'a>) -> Self {
        let paid = || {
            inputs
                .payments
                .iter()
                .filter(|p| p.status == PlanStatus::Paid)
        };
        Self {
            groups: &plan.groups,
            mapping: group_index(inputs.mappings),
            fixed_ids: inputs.fixed_ids,
            reimbursement_origins: paid()
                .filter_map(|p| {
                    Some((
                        p.transaction_id.as_deref()?,
                        p.reimbursement_for.as_deref()?,
                    ))
                })
                .filter(|(_, origin)| !origin.is_empty())
                .collect(),
            paid_ids: paid()
                .filter(|p| p.direction == Direction::Outflow)
                .filter_map(|p| p.transaction_id.as_deref())
                .collect(),
            events: inputs.events,
        }
    }

    /// The event that owns `t`: one that picked it by hand, else one whose
    /// days hold it when it is day-to-day spending (not a bill, not a paid
    /// plan, not money moved).
    pub fn event(&self, t: &Tx) -> Option<&'a EventClaim> {
        if self.events.is_empty() {
            return None;
        }
        // Money back follows the purchase an event picked by hand.
        let id = t.repays.as_deref().unwrap_or(&t.transaction_id);
        let day_to_day = !self.fixed_ids.contains(id)
            && !self.paid_ids.contains(id)
            && !is_subscription(t)
            && self
                .source_group(t.category.as_deref())
                .is_none_or(|g| !MOVED_GROUPS.contains(&g) && g != SUBSCRIPTIONS);
        events::owner(
            self.events,
            id,
            t.effective_on(),
            &t.currency,
            day_to_day,
            t.kind == Kind::Refund,
        )
    }

    /// The reviewed group of a category.
    pub fn source_group(&self, category: Option<&str>) -> Option<&'a str> {
        self.mapping.get(category.unwrap_or("")).copied().flatten()
    }

    /// A plan group's id, or `"fixed"`, `"extras"` (a paid one-off plan) or
    /// `"unplanned"`.
    pub fn key(&self, t: &Tx) -> &'a str {
        if let Some(event) = self.event(t) {
            return &event.key;
        }
        if self.fixed_ids.contains(&t.transaction_id) {
            return "fixed";
        }
        let id = self
            .reimbursement_origins
            .get(t.transaction_id.as_str())
            .copied()
            .or(t.repays.as_deref())
            .unwrap_or(&t.transaction_id);
        budget_owner(
            self.groups,
            t.category.as_deref(),
            self.source_group(t.category.as_deref()),
            Some(id),
        )
        .unwrap_or(if self.paid_ids.contains(t.transaction_id.as_str()) {
            "extras"
        } else {
            "unplanned"
        })
    }
}

/// A subscription the budget may not know as a bill yet: a bank recurring
/// debit, or the plain "Subscriptions" category. Never an event's.
fn is_subscription(t: &Tx) -> bool {
    is_recurring_debit(t.description.as_deref())
        || t.category
            .as_deref()
            .is_some_and(|c| c.trim().eq_ignore_ascii_case("subscriptions"))
}

/// True for the outflows and refunds of the plan's currency booked by `now`.
pub fn counts(t: &Tx, plan: &BudgetPlan, now: &Zoned) -> bool {
    matches!(t.kind, Kind::Outflow | Kind::Refund)
        && t.currency == plan.currency
        && t.occurred_at.timestamp() <= now.timestamp()
}

/// The budget month a purchase belongs to.
pub fn month_of(t: &Tx, inputs: &BudgetInputs) -> Date {
    match inputs.resolver {
        Some(resolver) => resolver.month_of(t),
        None => t.effective_on().first_of_month(),
    }
}

pub(crate) fn signed(t: &Tx) -> Decimal {
    if t.kind == Kind::Refund {
        -t.amount
    } else {
        t.amount
    }
}

/// Budget one month. `period_start` is the local day a closed month's cutoff
/// hands over to the plan's month (its first day by default).
pub fn monthly_budget(
    plan: &BudgetPlan,
    subscriptions: &SubscriptionReport,
    period_start: Option<Date>,
    inputs: &BudgetInputs,
) -> MonthlyBudget {
    let now = inputs.now;
    let today = now.date();
    let month = day_of(&plan.month).unwrap_or_else(|| today.first_of_month());
    let current_month = inputs
        .current_month
        .unwrap_or_else(|| today.first_of_month());
    let start = period_start.unwrap_or(month);
    let month_end = month.last_of_month();
    let period_days = (days_between(start, month_end) + 1).max(0);
    let elapsed_days =
        usize::try_from(period_days.min((days_between(start, today) + 1).max(0))).unwrap_or(0);
    let ownership = Ownership::new(plan, inputs);
    let source_group = |category: Option<&str>| ownership.source_group(category);
    let history_months: Vec<Date> = (1 - HISTORY_MONTHS..=0)
        .map(|offset| shift_month(month, offset))
        .collect();
    let mut history: HashMap<String, Vec<Decimal>> = HashMap::new();
    let mut rows: HashMap<String, Vec<&Tx>> = HashMap::new();
    let mut purchases = Vec::new();
    let paid_back = crate::personal::paid_back(inputs.transactions);
    let descriptions: HashMap<&str, &str> = inputs
        .transactions
        .iter()
        .filter(|t| paid_back.contains_key(t.transaction_id.as_str()))
        .map(|t| {
            let d = [t.description.as_deref(), t.category.as_deref()]
                .into_iter()
                .flatten()
                .find(|s| !s.is_empty())
                .unwrap_or("Purchase");
            (t.transaction_id.as_str(), d)
        })
        .collect();
    let mut picked_ahead: HashMap<&str, Decimal> = HashMap::new();
    // When in the week and the month each line usually spends.
    let mut patterns: HashMap<&str, DaySums> = HashMap::new();
    let mut outside_days: HashMap<&str, Decimal> = HashMap::new();
    for t in inputs.transactions {
        if !counts(t, plan, now) {
            continue;
        }
        let on = t.effective_on();
        let tx_month = month_of(t, inputs);
        let key = ownership.key(t);
        let amount = signed(t);
        // Picked in from before the first day: money already gone, which
        // comes off what the days themselves have.
        if let Some(event) = ownership.event(t)
            && on < event.starts
            && !event.tied.contains_key(&t.transaction_id)
        {
            *picked_ahead.entry(key).or_default() += amount;
        }
        let Some(index) = history_months.iter().position(|m| *m == tx_month) else {
            continue;
        };
        history
            .entry(key.to_owned())
            .or_insert_with(|| vec![Decimal::ZERO; history_months.len()])[index] += amount;
        if tx_month < month {
            patterns.entry(key).or_default().add(on, tx_month, amount);
        }
        if tx_month != month {
            continue;
        }
        // An event's payments of this month that are not its days': a
        // bought part's, or one from before the first day.
        if let Some(event) = ownership.event(t)
            && (on < event.starts || event.tied.contains_key(&t.transaction_id))
        {
            *outside_days.entry(key).or_default() += amount;
        }
        rows.entry(key.to_owned()).or_default().push(t);
        if key != "fixed" {
            let description = [t.description.as_deref(), t.category.as_deref()]
                .into_iter()
                .flatten()
                .find(|s| !s.is_empty())
                .unwrap_or("Purchase");
            purchases.push(BudgetPurchase {
                id: t.transaction_id.clone(),
                description: description.to_owned(),
                category: t.category.clone(),
                amount,
                occurred_on: on.to_string(),
                budget_group_id: (key != "unplanned").then(|| key.to_owned()),
                paid_back: paid_back.get(t.transaction_id.as_str()).copied(),
                repays: t
                    .repays
                    .as_deref()
                    .and_then(|origin| descriptions.get(origin))
                    .map(|d| (*d).to_owned()),
            });
        }
    }

    let mut extra_pending = Decimal::ZERO;
    let mut pending: HashMap<&str, Decimal> = HashMap::new();
    for p in inputs.payments {
        let Some(due_on) = day_of(&p.due_on) else {
            continue;
        };
        if p.direction != Direction::Outflow
            || p.status == PlanStatus::Paid
            || p.amount.currency != plan.currency
            || !(plan_month(due_on, month, period_start) == month
                || (p.pending && due_on < month && month == current_month))
        {
            continue;
        }
        let category = p.match_category.as_str();
        match budget_owner(
            &plan.groups,
            Some(category),
            source_group(Some(category)),
            None,
        ) {
            Some(owner) => *pending.entry(owner).or_default() += p.amount.amount,
            None => extra_pending += p.amount.amount,
        }
    }

    let last = |key: &str| {
        history
            .get(key)
            .and_then(|h| h.last().copied())
            .unwrap_or_default()
    };
    let row = |key: &str, name: &str, planned: Decimal, extra_pending: Decimal| {
        let items = rows.get(key).map(Vec::as_slice).unwrap_or_default();
        // Python groups in first-seen order, then sorts stably by name.
        let mut order: Vec<Option<&str>> = Vec::new();
        let mut by_category: HashMap<Option<&str>, Vec<&Tx>> = HashMap::new();
        for t in items {
            let category = t.category.as_deref();
            by_category
                .entry(category)
                .or_insert_with(|| {
                    order.push(category);
                    Vec::new()
                })
                .push(t);
        }
        order.sort_by_key(|c| c.unwrap_or(""));
        let categories: Vec<BudgetCategory> = order
            .into_iter()
            .map(|category| {
                let txs = &by_category[&category];
                BudgetCategory {
                    category: category.map(str::to_owned),
                    source_group: source_group(category).map(str::to_owned),
                    spent: txs.iter().map(|t| signed(t)).sum(),
                    count: txs.len(),
                }
            })
            .collect();
        let spent: Decimal = categories.iter().map(|c| c.spent).sum();
        let mut daily = vec![Decimal::ZERO; elapsed_days];
        for t in items {
            // Assigned to this month but dated before its start (a late
            // arrival after the previous cutoff): count it on the first day.
            let index = usize::try_from(days_between(start, t.effective_on()).max(0)).unwrap_or(0);
            if let Some(day) = daily.get_mut(index) {
                *day += signed(t);
            }
        }
        let pending_here = pending.get(key).copied().unwrap_or_default();
        BudgetRow {
            id: key.to_owned(),
            name: name.to_owned(),
            planned,
            spent,
            remaining: planned - spent,
            reserved: (planned - spent - pending_here).max(Decimal::ZERO),
            scheduled: if key == "extras" {
                extra_pending
            } else {
                pending_here.min((planned - spent).max(Decimal::ZERO))
            },
            categories,
            history: history
                .get(key)
                .cloned()
                .unwrap_or_else(|| vec![Decimal::ZERO; history_months.len()]),
            daily_spending: daily,
            elapsed_days,
            expected: Vec::new(),
            to_events: Vec::new(),
            week: None,
        }
    };

    let fixed_remaining: Decimal = subscriptions
        .remaining_costs
        .iter()
        .filter(|m| m.currency == plan.currency)
        .map(|m| m.amount)
        .sum();
    let fixed = row(
        "fixed",
        "Fixed expenses",
        last("fixed") + fixed_remaining,
        extra_pending,
    );
    let mut groups: Vec<BudgetRow> = plan
        .groups
        .iter()
        .map(|g| row(&g.id, &g.name, g.amount, extra_pending))
        .collect();
    let mut event_rows = Vec::new();
    for claim in inputs.events.iter().filter(|c| c.currency == plan.currency) {
        let ahead = picked_ahead
            .get(claim.key.as_str())
            .copied()
            .unwrap_or_default()
            // As in `events::days_money`: refunds never count for more than they undo.
            .max(Decimal::ZERO);
        let days_money = (claim.rest - ahead).max(Decimal::ZERO);
        let share = events::shares(claim, days_money)
            .into_iter()
            .find(|(m, _)| *m == month)
            .map(|(_, share)| share);
        if share.is_none() && !rows.contains_key(&claim.key) {
            continue;
        }
        // Planned: the month's share of the days, and what was paid
        // outside them (that money was planned when it was paid).
        let outside = outside_days
            .get(claim.key.as_str())
            .copied()
            .unwrap_or_default()
            .max(Decimal::ZERO);
        let mut event_row = row(
            &claim.key,
            &claim.name,
            share.unwrap_or_default() + outside,
            Decimal::ZERO,
        );
        event_row.reserved = Decimal::ZERO;
        event_row.scheduled = Decimal::ZERO;
        // The running month's groups hand over what they usually spend on
        // the event's days: those days are not theirs.
        if let (Some(share), true) = (share, month == current_month) {
            let released = release(claim, share, month, plan, &mut groups);
            if released > Decimal::ZERO {
                event_row.expected.push((USUAL_DAYS.to_owned(), released));
            }
        }
        event_rows.push(event_row);
    }
    extra_pending += groups
        .iter()
        .map(|g| {
            let pending_here = pending.get(g.id.as_str()).copied().unwrap_or_default();
            (pending_here - g.remaining.max(Decimal::ZERO)).max(Decimal::ZERO)
        })
        .sum::<Decimal>();
    // After the events took their days' share.
    if month == current_month {
        let past: Vec<Date> = history_months
            .iter()
            .copied()
            .filter(|m| *m < month)
            .collect();
        for g in &mut groups {
            let profile = patterns
                .get(g.id.as_str())
                .map_or_else(DayProfile::even, |sums| sums.profile(&past));
            g.week = week_limit(
                g.planned,
                &g.daily_spending,
                start,
                today,
                month_end,
                &profile,
            );
        }
    }
    let extras = row(
        "extras",
        "Extra payments",
        last("extras") + extra_pending,
        extra_pending,
    );
    let unplanned = row(
        "unplanned",
        "Unplanned spending",
        Decimal::ZERO,
        extra_pending,
    );
    purchases.sort_by(|a, b| (&b.occurred_on, &b.id).cmp(&(&a.occurred_on, &a.id)));
    let groups_planned: Decimal = groups.iter().map(|g| g.planned).sum();
    let groups_spent: Decimal = groups.iter().map(|g| g.spent).sum();
    let events_spent: Decimal = event_rows.iter().map(|e| e.spent).sum();
    MonthlyBudget {
        plan: plan.clone(),
        reserved: groups.iter().map(|g| g.reserved).sum(),
        planned: fixed.planned
            + extras.planned
            + groups_planned
            + event_rows.iter().map(|e| e.planned).sum::<Decimal>(),
        spent: fixed.spent + extras.spent + (unplanned.spent + groups_spent) + events_spent,
        fixed,
        groups,
        unplanned,
        extras,
        purchases,
        history_months: history_months.iter().map(Date::to_string).collect(),
        overruns: Vec::new(),
        recurring_extras: None,
        events: event_rows,
    }
}

/// Lower each day-to-day group's reserve by its usual spending on the
/// event's days in `month`, never below zero and never more in total than
/// the event's `share` of the month. Returns what was handed over.
fn release(
    claim: &EventClaim,
    share: Decimal,
    month: Date,
    plan: &BudgetPlan,
    groups: &mut [BudgetRow],
) -> Decimal {
    let days = events::days_in(claim, month);
    let mut asks: Vec<(usize, Decimal)> = groups
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            plan.groups
                .iter()
                .find(|g| g.id == row.id)
                .is_some_and(|g| {
                    !g.source_groups
                        .iter()
                        .any(|s| MOVED_GROUPS.contains(&s.as_str()))
                })
        })
        .filter_map(|(i, row)| {
            let usual = crate::wishes::goals::usual(&row.history)?;
            let ask = events::usual_share(usual, month, days).min(row.reserved);
            (ask > Decimal::ZERO).then_some((i, ask))
        })
        .collect();
    let total: Decimal = asks.iter().map(|(_, ask)| *ask).sum();
    if total > share {
        let cap = share.max(Decimal::ZERO);
        for (_, ask) in &mut asks {
            *ask = (*ask * cap / total).round_dp(2);
        }
    }
    let mut released = Decimal::ZERO;
    for (i, ask) in asks {
        if ask <= Decimal::ZERO {
            continue;
        }
        groups[i].reserved -= ask;
        groups[i].to_events.push((claim.name.clone(), ask));
        released += ask;
    }
    released
}

/// Every currency the owner holds or spends, by code.
pub(crate) fn held_currencies<'c>(
    ctx: &Ctx<'c>,
    spending: &'c [Tx],
) -> BTreeMap<&'c str, &'c Currency> {
    let mut currencies: BTreeMap<&str, &Currency> = BTreeMap::new();
    for currency in ctx
        .snap
        .accounts
        .iter()
        .map(|a| a.currency())
        .chain(spending.iter().map(|t| &t.currency))
    {
        currencies.entry(currency.code.as_str()).or_insert(currency);
    }
    currencies
}

/// The current and next budget month for every currency the owner holds or
/// spends, from the saved plan or the default one (the dashboard's
/// `monthly_budgets`). The subscription reports are the calendar months that
/// fund each budget month (`budget_calendar_offset` and the one after).
pub fn monthly_budgets(
    ctx: &Ctx,
    spending: &[Tx],
    payments: &[PlannedPaymentView],
    current_subscriptions: &SubscriptionReport,
    next_subscriptions: &SubscriptionReport,
) -> Vec<MonthlyBudget> {
    let snap = ctx.snap;
    let currencies = held_currencies(ctx, spending);
    let fixed_ids = budget_fixed_ids(ctx, spending);
    let current_month = ctx.current_month();
    let inputs = BudgetInputs {
        transactions: spending,
        mappings: &snap.group_mappings,
        now: &ctx.now,
        fixed_ids: &fixed_ids,
        payments,
        resolver: Some(&ctx.resolver),
        current_month: Some(current_month),
        events: &ctx.events,
    };
    [
        (current_month, current_subscriptions),
        (shift_month(current_month, 1), next_subscriptions),
    ]
    .into_iter()
    .flat_map(|(month, subscriptions)| {
        let inputs = &inputs;
        currencies.values().map(move |currency| {
            let plan = plan_for(&snap.budget_plans, month, currency);
            let mut budget = monthly_budget(
                &plan,
                subscriptions,
                Some(ctx.resolver.period_start_date(month)),
                inputs,
            );
            budget.overruns = overruns(&budget, &snap.budget_plans, current_month);
            if month == current_month {
                budget.recurring_extras = recurring_extras(&budget);
            }
            budget
        })
    })
    .collect()
}

/// This week's share of a line: what was left on the week's first day,
/// spread evenly over the days from then to `month_end`, against what the
/// week has spent so far. `daily[i]` is the spending of `start + i` days.
pub fn week_limit(
    planned: Decimal,
    daily: &[Decimal],
    start: Date,
    today: Date,
    month_end: Date,
    profile: &DayProfile,
) -> Option<this_is_giedrius_types::report::budget::WeekLimit> {
    if planned <= Decimal::ZERO || today < start || today > month_end {
        return None;
    }
    let monday = today
        .checked_sub(jiff::Span::new().days(i64::from(today.weekday().to_monday_zero_offset())))
        .ok()?;
    let sunday = monday.checked_add(jiff::Span::new().days(6)).ok()?;
    let (first, last) = (monday.max(start), sunday.min(month_end));
    let index = |d: Date| usize::try_from(days_between(start, d)).unwrap_or(0);
    let sum =
        |from: usize, to: usize| -> Decimal { daily.iter().take(to).skip(from).copied().sum() };
    let before = sum(0, index(first));
    let left_then = (planned - before).max(Decimal::ZERO);
    let weights = |from: Date, to: Date| -> Decimal {
        from.series(jiff::Span::new().days(1))
            .take_while(|d| *d <= to)
            .map(|d| profile.weight(d))
            .sum()
    };
    let rest = weights(first, month_end);
    let limit = if rest > Decimal::ZERO {
        (left_then * weights(first, last) / rest).round_dp(2)
    } else {
        Decimal::ZERO
    };
    let spent = sum(index(first), index(today) + 1);
    Some(this_is_giedrius_types::report::budget::WeekLimit {
        starts: first.to_string(),
        ends: last.to_string(),
        limit,
        spent,
        left: limit - spent,
        follows_pattern: profile.learned,
    })
}

/// Which part of the month a day is in: days 1–7, 8–14, 15–21, 22–end.
fn month_part(day: Date) -> usize {
    usize::try_from((day.day() - 1) / 7).unwrap_or(0).min(3)
}

/// A line's past spending by weekday and by part of the month.
#[derive(Clone, Debug, Default)]
struct DaySums {
    weekday: [Decimal; 7],
    part: [Decimal; 4],
    months: HashSet<Date>,
}

impl DaySums {
    fn add(&mut self, on: Date, month: Date, amount: Decimal) {
        self.weekday[usize::from(on.weekday().to_monday_zero_offset().unsigned_abs())] += amount;
        self.part[month_part(on)] += amount;
        if amount > Decimal::ZERO {
            self.months.insert(month);
        }
    }

    /// Per-day averages against the overall one, trusted more with more
    /// months behind them: `past` are the finished months looked at.
    fn profile(&self, past: &[Date]) -> DayProfile {
        let (mut weekday_days, mut part_days) = ([0_i64; 7], [0_i64; 4]);
        for month in past {
            for day in month
                .series(jiff::Span::new().days(1))
                .take_while(|d| d.first_of_month() == *month)
            {
                weekday_days[usize::from(day.weekday().to_monday_zero_offset().unsigned_abs())] +=
                    1;
                part_days[month_part(day)] += 1;
            }
        }
        let total: Decimal = self.part.iter().map(|v| (*v).max(Decimal::ZERO)).sum();
        let days: i64 = part_days.iter().sum();
        if total <= Decimal::ZERO || days == 0 || self.months.len() < 2 {
            return DayProfile::even();
        }
        let average = total / Decimal::from(days);
        // Two months of history count for half, four or more for 80%.
        let trust =
            (Decimal::from(self.months.len().min(4)) / Decimal::from(5)).min(Decimal::new(8, 1));
        let factor = |sum: Decimal, count: i64| {
            if count == 0 {
                return Decimal::ONE;
            }
            let ratio = (sum.max(Decimal::ZERO) / Decimal::from(count) / average)
                .clamp(Decimal::new(2, 1), Decimal::from(3));
            Decimal::ONE + trust * (ratio - Decimal::ONE)
        };
        DayProfile {
            weekday: std::array::from_fn(|i| factor(self.weekday[i], weekday_days[i])),
            part: std::array::from_fn(|i| factor(self.part[i], part_days[i])),
            learned: true,
        }
    }
}

/// How much of a line's spending a day usually takes, relative to an
/// average day: its weekday's factor times its part of the month's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayProfile {
    /// Monday first.
    pub weekday: [Decimal; 7],
    pub part: [Decimal; 4],
    /// From past spending; `false` spreads evenly.
    pub learned: bool,
}

impl DayProfile {
    pub fn even() -> Self {
        Self {
            weekday: [Decimal::ONE; 7],
            part: [Decimal::ONE; 4],
            learned: false,
        }
    }

    pub fn weight(&self, day: Date) -> Decimal {
        self.weekday[usize::from(day.weekday().to_monday_zero_offset().unsigned_abs())]
            * self.part[month_part(day)]
    }
}

/// Finished months in a row over plan before a line counts as never met.
pub const OVERRUN_MONTHS: usize = 3;

/// Budget lines over their plan in each of the last [`OVERRUN_MONTHS`] or
/// more finished months (before `current_month`), each month judged
/// against the plan it ran on.
pub fn overruns(
    budget: &MonthlyBudget,
    saved: &[BudgetPlan],
    current_month: Date,
) -> Vec<this_is_giedrius_types::report::budget::BudgetOverrun> {
    let months: Vec<Date> = budget
        .history_months
        .iter()
        .filter_map(|m| day_of(m))
        .collect();
    let currency = &budget.plan.currency;
    let past_plans: Vec<(usize, BudgetPlan)> = months
        .iter()
        .enumerate()
        .filter(|(_, m)| **m < current_month)
        .map(|(i, m)| (i, plan_for(saved, *m, currency)))
        .collect();
    let mut out = Vec::new();
    for row in &budget.groups {
        if row.planned <= Decimal::ZERO {
            continue;
        }
        // Newest finished month first, while each was over its own plan.
        let mut run: Vec<(Date, Decimal)> = Vec::new();
        for (i, plan) in past_plans.iter().rev() {
            let planned = plan
                .groups
                .iter()
                .find(|g| g.id == row.id)
                .map(|g| g.amount);
            let spent = row.history.get(*i).copied().unwrap_or_default();
            match planned {
                Some(p) if p > Decimal::ZERO && spent > p => run.push((months[*i], spent)),
                _ => break,
            }
        }
        if run.len() < OVERRUN_MONTHS {
            continue;
        }
        let total: Decimal = run.iter().map(|(_, s)| *s).sum();
        let recent: Decimal = run.iter().take(OVERRUN_MONTHS).map(|(_, s)| *s).sum();
        let ten = Decimal::TEN;
        let suggested = (recent / Decimal::from(OVERRUN_MONTHS) / ten).ceil() * ten;
        if suggested <= row.planned {
            continue;
        }
        out.push(this_is_giedrius_types::report::budget::BudgetOverrun {
            group_id: row.id.clone(),
            name: row.name.clone(),
            months_over: run.len(),
            since: run.last().map(|(m, _)| m.to_string()).unwrap_or_default(),
            planned: row.planned,
            average: (total / Decimal::from(run.len())).round_dp(2),
            suggested,
        });
    }
    out
}

/// Months looked at for one-offs that keep coming: this one and the two before.
pub const EXTRAS_WINDOW: usize = 3;
/// The budget line the owner adds to set money aside for one-offs.
pub const ONE_OFFS_GROUP: &str = "one-offs";
/// One-off spending below this in a month is not worth a pot.
pub const EXTRAS_NOTICEABLE: Decimal = Decimal::from_parts(100, 0, 0, false, 0);

/// One-off payments in at least two of the last [`EXTRAS_WINDOW`] months
/// (this one included): a monthly cost to set aside for, at their average
/// over the window.
pub fn recurring_extras(
    budget: &MonthlyBudget,
) -> Option<this_is_giedrius_types::report::budget::RecurringExtras> {
    // The owner already sets money aside for them.
    if budget.plan.groups.iter().any(|g| g.id == ONE_OFFS_GROUP) {
        return None;
    }
    let history = &budget.extras.history;
    let start = history.len().checked_sub(EXTRAS_WINDOW)?;
    let months: Vec<(String, Decimal)> = budget
        .history_months
        .iter()
        .skip(start)
        .zip(&history[start..])
        .map(|(m, s)| (m.clone(), *s))
        .collect();
    let noticed = months
        .iter()
        .filter(|(_, s)| *s >= EXTRAS_NOTICEABLE)
        .count();
    if noticed < 2 {
        return None;
    }
    let total: Decimal = months.iter().map(|(_, s)| (*s).max(Decimal::ZERO)).sum();
    let ten = Decimal::TEN;
    let monthly = (total / Decimal::from(months.len()) / ten).ceil() * ten;
    Some(this_is_giedrius_types::report::budget::RecurringExtras {
        months,
        months_with_extras: noticed,
        monthly,
    })
}

/// What every event has spent, read from the ledger: the payments picked
/// in ahead, the spending of its days by budget month, and each
/// transaction it owns.
pub fn event_spending(
    ctx: &Ctx,
    spending: &[Tx],
    payments: &[PlannedPaymentView],
) -> Vec<EventSpend> {
    if ctx.events.is_empty() {
        return Vec::new();
    }
    let fixed_ids = budget_fixed_ids(ctx, spending);
    let inputs = BudgetInputs {
        transactions: spending,
        mappings: &ctx.snap.group_mappings,
        now: &ctx.now,
        fixed_ids: &fixed_ids,
        payments,
        resolver: Some(&ctx.resolver),
        current_month: Some(ctx.current_month()),
        events: &ctx.events,
    };
    let plan = default_budget(ctx.current_month(), &Currency::eur());
    let ownership = Ownership::new(&plan, &inputs);
    let mut out: Vec<EventSpend> = ctx
        .events
        .iter()
        .map(|claim| EventSpend {
            wish_id: claim.wish_id.clone(),
            ..EventSpend::default()
        })
        .collect();
    for t in spending {
        if !matches!(t.kind, Kind::Outflow | Kind::Refund)
            || t.occurred_at.timestamp() > ctx.now.timestamp()
        {
            continue;
        }
        let Some(claim) = ownership.event(t) else {
            continue;
        };
        let Some(spend) = out.iter_mut().find(|s| s.wish_id == claim.wish_id) else {
            continue;
        };
        let on = t.effective_on();
        let amount = signed(t);
        let part_id = claim.tied.get(&t.transaction_id).cloned();
        if part_id.is_none() {
            if on < claim.starts {
                spend.picked_ahead += amount;
            } else {
                let month = month_of(t, &inputs).to_string();
                match spend.by_month.iter_mut().find(|(m, _)| *m == month) {
                    Some((_, sum)) => *sum += amount,
                    None => spend.by_month.push((month, amount)),
                }
            }
        }
        let description = [t.description.as_deref(), t.category.as_deref()]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty())
            .unwrap_or("Purchase");
        spend.transactions.push(EventTransaction {
            transaction_id: t.transaction_id.clone(),
            description: description.to_owned(),
            on: on.to_string(),
            amount,
            picked: claim.picked.contains(&t.transaction_id),
            part_id,
        });
    }
    for spend in &mut out {
        spend.by_month.sort();
        spend
            .transactions
            .sort_by(|a, b| (&b.on, &b.transaction_id).cmp(&(&a.on, &a.transaction_id)));
    }
    out
}

/// Label of the unplanned row's estimate.
pub const EXPECTED_UNPLANNED: &str = "Expected for the rest of the month";

/// Add the estimates to the budgets: each predicted bill joins the fixed
/// expenses of the month it is due in, and the running month's unplanned row
/// plans what was spent plus what the outlook still expects.
pub fn apply_estimates(
    budgets: &mut [MonthlyBudget],
    current_month: Date,
    expected_unplanned: impl Fn(&Currency) -> Decimal,
    predicted_bills: &[PredictedBill],
    bill_currency: &str,
) {
    for budget in budgets {
        let Some(month) = day_of(&budget.plan.month) else {
            continue;
        };
        if budget.plan.currency.code == bill_currency {
            for bill in predicted_bills.iter().filter(|b| {
                b.amount > Decimal::ZERO
                    && day_of(&b.due_on).is_some_and(|d| d.first_of_month() == month)
            }) {
                budget.fixed.planned += bill.amount;
                budget.fixed.remaining += bill.amount;
                budget.fixed.expected.push((
                    format!("{} (predicted, due {})", bill.category, bill.due_on),
                    bill.amount,
                ));
                budget.planned += bill.amount;
            }
        }
        let expected = expected_unplanned(&budget.plan.currency);
        if month == current_month && expected > Decimal::ZERO {
            let row = &mut budget.unplanned;
            row.planned = row.spent + expected;
            row.remaining = expected;
            row.expected.push((EXPECTED_UNPLANNED.to_owned(), expected));
            budget.planned += row.planned;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use jiff::civil::date;
    use jiff::tz::TimeZone;
    use this_is_giedrius_types::report::UnitMoney;

    pub(crate) fn now() -> Zoned {
        "2026-09-10T12:00:00+00:00[UTC]".parse().unwrap()
    }

    fn month() -> Date {
        date(2026, 9, 1)
    }

    pub(crate) fn tx(id: &str, amount: &str) -> Tx {
        Tx {
            transaction_id: id.into(),
            ledger_id: 1,
            account_id: "daily".into(),
            counterparty_account_id: None,
            kind: Kind::Outflow,
            amount: amount.parse().unwrap(),
            currency: Currency::eur(),
            occurred_at: now(),
            purchased_on: None,
            description: None,
            counterparty_name: None,
            group_id: None,
            category: Some("Jumbo".into()),
            subscription_id: None,
            source_country: None,
            destination_country: None,
            transfer_evidence: None,
            repays: None,
        }
    }

    fn with_category(t: Tx, category: Option<&str>) -> Tx {
        Tx {
            category: category.map(Into::into),
            ..t
        }
    }

    fn payment(id: &str, category: &str, amount: &str, status: PlanStatus) -> PlannedPaymentView {
        PlannedPaymentView {
            plan_id: id.into(),
            name: id.into(),
            match_category: category.into(),
            direction: Direction::Outflow,
            amount: UnitMoney {
                amount: amount.parse().unwrap(),
                currency: Currency::eur(),
            },
            due_on: "2026-09-01".into(),
            created_at: "2026-09-10T12:00:00Z".into(),
            reimbursement_for: None,
            pending: false,
            account_id: None,
            match_description: None,
            status,
            paid_on: None,
            transaction_id: None,
            candidate_count: 0,
            candidates: Vec::new(),
            by_hand: false,
        }
    }

    fn paid(p: PlannedPaymentView, tx_id: &str) -> PlannedPaymentView {
        PlannedPaymentView {
            status: PlanStatus::Paid,
            transaction_id: Some(tx_id.into()),
            paid_on: Some("2026-09-10".into()),
            ..p
        }
    }

    pub(crate) fn empty_subscriptions() -> SubscriptionReport {
        SubscriptionReport {
            fetched_at: None,
            through_date: "2026-09-10".into(),
            stale: false,
            rows: Vec::new(),
            expected_costs: Vec::new(),
            remaining_costs: Vec::new(),
            scheduled_payments: Vec::new(),
            unmatched_count: 0,
            evidence_start: "2026-09-01".into(),
            category_matched_names: Vec::new(),
        }
    }

    fn mappings() -> Vec<GroupMapping> {
        [
            ("Jumbo", "Groceries"),
            ("Cafe", "Coffee"),
            ("Restaurant", "Eating out"),
        ]
        .into_iter()
        .map(|(category, group)| GroupMapping {
            category: category.into(),
            group: Some(group.into()),
            revision: 1,
        })
        .collect()
    }

    fn report(
        plan: Option<BudgetPlan>,
        transactions: &[Tx],
        payments: &[PlannedPaymentView],
        fixed: &[&str],
    ) -> MonthlyBudget {
        report_with_events(plan, transactions, payments, fixed, &[])
    }

    fn report_with_events(
        plan: Option<BudgetPlan>,
        transactions: &[Tx],
        payments: &[PlannedPaymentView],
        fixed: &[&str],
        events: &[EventClaim],
    ) -> MonthlyBudget {
        let fixed_ids: HashSet<String> = fixed.iter().map(|s| (*s).to_owned()).collect();
        let mappings = mappings();
        let now = now();
        let plan = plan.unwrap_or_else(|| default_budget(month(), &Currency::eur()));
        monthly_budget(
            &plan,
            &empty_subscriptions(),
            None,
            &BudgetInputs {
                transactions,
                mappings: &mappings,
                now: &now,
                fixed_ids: &fixed_ids,
                payments,
                resolver: None,
                current_month: None,
                events,
            },
        )
    }

    /// `t` booked on `day` (`YYYY-MM-DD`).
    fn on(t: Tx, day: &str) -> Tx {
        Tx {
            occurred_at: format!("{day}T12:00:00+00:00[UTC]").parse().unwrap(),
            ..t
        }
    }

    #[test]
    fn a_line_over_plan_three_finished_months_running_gets_a_new_plan() {
        let mut rows = Vec::new();
        for (i, (day, amount)) in [
            ("2026-05-15", "50"),
            ("2026-06-15", "480"),
            ("2026-07-15", "530"),
            ("2026-08-15", "505"),
            ("2026-09-05", "40"),
        ]
        .into_iter()
        .enumerate()
        {
            rows.push(on(
                with_category(tx(&format!("r{i}"), amount), Some("Restaurant")),
                day,
            ));
            rows.push(on(tx(&format!("g{i}"), "200"), day));
        }
        let budget = report(None, &rows, &[], &[]);
        let found = overruns(&budget, &[], month());
        assert_eq!(found.len(), 1, "{found:?}");
        let o = &found[0];
        assert_eq!((o.group_id.as_str(), o.months_over), ("food-out", 3));
        assert_eq!(o.since, "2026-06-01");
        assert_eq!(o.planned, Decimal::from(100));
        assert_eq!(o.average, "505".parse::<Decimal>().unwrap());
        assert_eq!(o.suggested, Decimal::from(510));
        // Two months over is not yet a pattern.
        let budget = report(None, &rows[2..], &[], &[]);
        assert_eq!(overruns(&budget, &[], month()).len(), 1);
        let budget = report(None, &rows[4..], &[], &[]);
        assert!(overruns(&budget, &[], month()).is_empty());
    }

    #[test]
    fn one_offs_two_months_running_suggest_a_monthly_pot() {
        let mut budget = report(None, &[], &[], &[]);
        budget.extras.history = ["0", "0", "0", "0", "1110", "856"]
            .iter()
            .map(|v| v.parse().unwrap())
            .collect();
        let found = recurring_extras(&budget).expect("recurring");
        assert_eq!(found.months_with_extras, 2);
        assert_eq!(found.months.len(), 3);
        // (0 + 1110 + 856) / 3 = 655.33 → 660.
        assert_eq!(found.monthly, Decimal::from(660));
        budget.extras.history[4] = Decimal::from(40);
        assert!(recurring_extras(&budget).is_none());
        budget.extras.history[4] = Decimal::from(1110);
        budget
            .plan
            .groups
            .push(group(ONE_OFFS_GROUP, "One-offs", 660, &[]));
        assert!(recurring_extras(&budget).is_none());
    }

    #[test]
    fn a_week_gets_its_share_of_what_was_left_when_it_began() {
        // November 2026: Monday the 23rd, 8 days left from it.
        let start = date(2026, 11, 1);
        let mut daily = vec![Decimal::ZERO; 25];
        daily[4] = Decimal::from(120); // the 5th, before the week
        daily[22] = Decimal::from(10); // Monday the 23rd
        daily[24] = Decimal::from(7); // today, the 25th
        let week = week_limit(
            Decimal::from(200),
            &daily,
            start,
            date(2026, 11, 25),
            date(2026, 11, 30),
            &DayProfile::even(),
        )
        .expect("week");
        assert_eq!(
            (week.starts.as_str(), week.ends.as_str()),
            ("2026-11-23", "2026-11-29")
        );
        // 80 left over 8 days, 7 of them this week.
        assert_eq!(week.limit, Decimal::from(70));
        assert_eq!(week.spent, Decimal::from(17));
        assert_eq!(week.left, Decimal::from(53));
        // A week cut by the month's end: only its own days.
        let week = week_limit(
            Decimal::from(200),
            &daily,
            start,
            date(2026, 11, 30),
            date(2026, 11, 30),
            &DayProfile::even(),
        )
        .expect("last week");
        assert_eq!(week.starts, "2026-11-30");
        assert!(
            week_limit(
                Decimal::ZERO,
                &daily,
                start,
                date(2026, 11, 25),
                date(2026, 11, 30),
                &DayProfile::even()
            )
            .is_none()
        );
    }

    #[test]
    fn a_weekend_line_gets_more_of_a_week_with_its_weekend_in_it() {
        // Two past months spent only on Saturdays.
        let mut sums = DaySums::default();
        for (on, month) in [
            (date(2026, 9, 5), date(2026, 9, 1)),
            (date(2026, 9, 19), date(2026, 9, 1)),
            (date(2026, 10, 10), date(2026, 10, 1)),
            (date(2026, 10, 24), date(2026, 10, 1)),
        ] {
            sums.add(on, month, Decimal::from(40));
        }
        let profile = sums.profile(&[date(2026, 9, 1), date(2026, 10, 1)]);
        assert!(profile.learned);
        assert!(profile.weight(date(2026, 11, 28)) > profile.weight(date(2026, 11, 30)));
        let daily = vec![Decimal::ZERO; 25];
        let week = |profile: &DayProfile| {
            week_limit(
                Decimal::from(80),
                &daily,
                date(2026, 11, 1),
                date(2026, 11, 23),
                date(2026, 11, 30),
                profile,
            )
            .expect("week")
        };
        // Evenly, 7 of the 8 days left; with the Saturday in it, nearly all.
        assert_eq!(week(&DayProfile::even()).limit, Decimal::from(70));
        let weighted = week(&profile);
        assert!(weighted.follows_pattern);
        assert!(weighted.limit > Decimal::from(70), "{weighted:?}");
        assert!(weighted.limit < Decimal::from(80));
        // One month of history is not a pattern yet.
        let mut one = DaySums::default();
        one.add(date(2026, 10, 10), date(2026, 10, 1), Decimal::from(40));
        assert!(!one.profile(&[date(2026, 10, 1)]).learned);
    }

    /// Five days of September around the fixture's "today" (the 10th).
    fn parents() -> EventClaim {
        crate::events::tests::claim("2026-09-08", "2026-09-12")
    }

    /// €300 of groceries in each of the five months before September.
    fn usual_groceries() -> Vec<Tx> {
        ["04", "05", "06", "07", "08"]
            .iter()
            .map(|m| on(tx(&format!("g{m}"), "300"), &format!("2026-{m}-15")))
            .collect()
    }

    #[test]
    fn an_events_days_leave_the_groups_and_the_month_total_stays_whole() {
        let transactions = [tx("groceries", "50")];
        let plain = report(None, &transactions, &[], &[]);
        let view = report_with_events(None, &transactions, &[], &[], &[parents()]);
        assert_eq!(view.groups[0].spent, d(0));
        assert_eq!(view.events.len(), 1);
        assert_eq!(view.events[0].id, "event:e");
        assert_eq!(view.events[0].spent, d(50));
        assert_eq!(view.events[0].planned, d(400));
        assert_eq!(view.events[0].reserved, d(0));
        assert_eq!(
            view.purchases[0].budget_group_id.as_deref(),
            Some("event:e")
        );
        assert_eq!(view.spent, plain.spent);
        // What the owner planned for the days is part of the month's plan.
        assert_eq!(view.planned, plain.planned + d(400));
        // A bill on those days stays a bill.
        let view = report_with_events(None, &transactions, &[], &["groceries"], &[parents()]);
        assert_eq!(view.fixed.spent, d(50));
        assert!(view.events[0].spent.is_zero());
        // A subscription on those days is never the event's, linked to a
        // bill or not.
        let debit = Tx {
            description: Some("Incasso algemeen doorlopend Spotify".into()),
            ..tx("spotify", "11")
        };
        let plan = Tx {
            category: Some("Subscriptions".into()),
            ..tx("icloud", "3")
        };
        let view = report_with_events(None, &[debit, plan], &[], &[], &[parents()]);
        assert!(view.events[0].spent.is_zero());
        // Closed early: a purchase after it stays in its group, but money
        // back for the visit, dated inside the planned days, comes off it.
        let closed = EventClaim {
            ends: date(2026, 9, 9),
            ..parents()
        };
        let back = Tx {
            kind: Kind::Refund,
            ..on(tx("tikkie", "20"), "2026-09-10")
        };
        let after = on(tx("groceries", "50"), "2026-09-10");
        let early = on(tx("early", "50"), "2026-09-09");
        let view = report_with_events(None, &[early, after, back], &[], &[], &[closed]);
        assert_eq!(view.events[0].spent, d(30));
        assert_eq!(view.groups[0].spent, d(50));
        // A purchase outside the days stays in its group.
        let late = [on(tx("groceries", "50"), "2026-09-02")];
        let view = report_with_events(None, &late, &[], &[], &[parents()]);
        assert_eq!(view.groups[0].spent, d(50));
    }

    #[test]
    fn a_group_hands_the_event_its_usual_share_of_the_days() {
        // Five days of thirty at €300 a usual month: €50.
        let view = report_with_events(None, &usual_groceries(), &[], &[], &[parents()]);
        let groceries = &view.groups[0];
        assert_eq!(groceries.to_events, vec![("Parents".to_owned(), d(50))]);
        assert_eq!(groceries.reserved, d(250));
        assert_eq!(groceries.planned, d(300));
        assert_eq!(view.reserved, d(350));
        assert_eq!(
            view.events[0].expected,
            vec![(USUAL_DAYS.to_owned(), d(50))]
        );
        // A group without a usual month hands over nothing.
        assert!(view.groups[1].to_events.is_empty());
    }

    #[test]
    fn a_group_at_its_limit_has_nothing_to_hand_over() {
        let mut transactions = usual_groceries();
        transactions.push(on(tx("big", "300"), "2026-09-02"));
        let view = report_with_events(None, &transactions, &[], &[], &[parents()]);
        assert!(view.groups[0].to_events.is_empty());
        assert_eq!(view.groups[0].reserved, d(0));
    }

    #[test]
    fn the_groups_never_hand_over_more_than_the_event_plans_to_spend() {
        let cheap = EventClaim {
            rest: d(20),
            ..parents()
        };
        let view = report_with_events(None, &usual_groceries(), &[], &[], &[cheap]);
        assert_eq!(
            view.groups[0].to_events,
            vec![("Parents".to_owned(), d(20))]
        );
        assert_eq!(view.groups[0].reserved, d(280));
    }

    #[test]
    fn a_payment_picked_in_ahead_comes_off_the_money_for_the_days() {
        let mut claim = parents();
        claim.picked.insert("flight".into());
        let transactions = [on(tx("flight", "100"), "2026-08-01")];
        let view = report_with_events(None, &transactions, &[], &[], &[claim]);
        // Not this month's spending, but September's share is of €300.
        assert_eq!(view.events[0].planned, d(300));
        assert!(view.events[0].spent.is_zero());
        assert_eq!(view.groups[0].history[4], d(0));
    }

    #[test]
    fn a_refund_picked_in_ahead_does_not_add_to_the_money_for_the_days() {
        let mut claim = parents();
        claim.picked.insert("refund".into());
        let refund = Tx {
            kind: Kind::Refund,
            ..on(tx("refund", "50"), "2026-08-01")
        };
        let view = report_with_events(None, &[refund], &[], &[], &[claim]);
        // The days' €400 as planned, not €450.
        assert_eq!(view.events[0].planned, d(400));
    }

    #[test]
    fn a_payment_outside_the_days_is_planned_as_well_as_spent_on_the_events_row() {
        // A flight picked in, paid this month before the first day.
        let mut claim = parents();
        claim.picked.insert("flight".into());
        let transactions = [on(tx("flight", "100"), "2026-09-02")];
        let view = report_with_events(None, &transactions, &[], &[], &[claim]);
        let row = &view.events[0];
        // €300 for the days plus the €100 already paid: not over.
        assert_eq!((row.planned, row.spent), (d(400), d(100)));
        assert_eq!(row.remaining, d(300));
    }

    fn extra_group(id: &str, amount: i64) -> BudgetGroup {
        BudgetGroup {
            id: id.into(),
            name: id.into(),
            amount: Decimal::from(amount),
            source_groups: Vec::new(),
            categories: Vec::new(),
            transaction_ids: Vec::new(),
            account_id: None,
            importance: None,
            floor: None,
        }
    }

    fn d(n: i64) -> Decimal {
        Decimal::from(n)
    }

    #[test]
    fn combines_allowances_refunds_fixed_unplanned_and_purchase_overrides() {
        let mut plan = default_budget(month(), &Currency::eur());
        plan.groups.push(BudgetGroup {
            transaction_ids: vec!["dinner".into()],
            ..extra_group("event", 30)
        });
        let transactions = [
            tx("groceries", "50"),
            with_category(tx("coffee", "10"), Some("Cafe")),
            Tx {
                kind: Kind::Refund,
                ..with_category(tx("refund", "4"), Some("Cafe"))
            },
            with_category(tx("dinner", "25"), Some("Restaurant")),
            tx("bill", "15"),
            with_category(tx("unknown", "7"), None),
            Tx {
                kind: Kind::Transfer,
                ..tx("transfer", "100")
            },
            Tx {
                currency: Currency::new("USD"),
                ..tx("usd", "100")
            },
        ];
        let view = report(Some(plan), &transactions, &[], &["bill"]);
        let spent: Vec<Decimal> = view.groups.iter().map(|g| g.spent).collect();
        assert_eq!(spent, [d(50), d(6), d(25)]);
        assert_eq!(view.fixed.spent, d(15));
        assert_eq!(view.unplanned.spent, d(7));
        assert_eq!(view.spent, d(103));
        let food = &view.groups[1];
        assert_eq!(food.elapsed_days, 10);
        assert_eq!(food.daily_spending.iter().sum::<Decimal>(), food.spent);
        assert_eq!(food.daily_spending.last(), Some(&d(6)));
        assert_eq!(food.remaining, d(94));
        assert_eq!(food.categories[0].count, 2);
        assert_eq!(view.reserved, d(349));
        assert_eq!(view.purchases.len(), 5);
    }

    #[test]
    fn explicit_category_overrides_broad_group_and_shows_overspending() {
        let mut plan = default_budget(month(), &Currency::eur());
        plan.groups.push(BudgetGroup {
            categories: vec!["Jumbo".into()],
            ..extra_group("special", 10)
        });
        let view = report(Some(plan), &[tx("one", "15")], &[], &[]);
        assert_eq!(view.groups[0].spent, d(0));
        assert_eq!(view.groups[2].spent, d(15));
        assert_eq!(view.groups[2].remaining, d(-5));
        assert_eq!(view.groups[2].reserved, d(0));
        assert_eq!(view.spent, d(15));
    }

    #[test]
    fn pending_purchase_does_not_reserve_its_allowance_twice() {
        let order = PlannedPaymentView {
            pending: true,
            ..payment("order", "Jumbo", "50", PlanStatus::Pending)
        };
        let view = report(None, &[], std::slice::from_ref(&order), &[]);
        assert_eq!(view.groups[0].remaining, d(300));
        assert_eq!(view.groups[0].reserved, d(250));
        assert_eq!(view.reserved + order.amount.amount, d(400));
        let view = report(None, &[tx("order", "50")], &[paid(order, "order")], &[]);
        assert_eq!(view.reserved, d(350));
    }

    #[test]
    fn one_off_payment_moves_from_reserved_to_paid_without_double_counting() {
        let repair = payment("repair", "Repair", "80", PlanStatus::Upcoming);
        let pending = report(None, &[], std::slice::from_ref(&repair), &[]);
        assert_eq!(pending.extras.planned, d(80));
        assert_eq!(pending.extras.remaining, d(80));
        assert_eq!(pending.extras.scheduled, d(80));
        assert_eq!(pending.planned, d(480));
        let view = report(
            None,
            &[with_category(tx("repair", "80"), Some("Repair"))],
            &[paid(repair.clone(), "repair")],
            &[],
        );
        assert_eq!(view.extras.spent, d(80));
        assert_eq!(view.extras.remaining, d(0));
        assert_eq!(view.unplanned.spent, d(0));
        assert_eq!(view.spent, d(80));
        assert_eq!(view.purchases[0].budget_group_id.as_deref(), Some("extras"));
        let october = default_budget(date(2026, 10, 1), &Currency::eur());
        let next = report(Some(october), &[], &[repair], &[]);
        assert_eq!(next.extras.planned, d(0));
    }

    #[test]
    fn pending_payment_above_allowance_adds_only_the_excess_to_the_plan() {
        let order = payment("large-order", "Jumbo", "350", PlanStatus::Upcoming);
        let view = report(None, &[], &[order], &[]);
        assert_eq!(view.groups[0].reserved, d(0));
        assert_eq!(view.groups[0].scheduled, d(300));
        assert_eq!(view.extras.scheduled, d(50));
        assert_eq!(view.extras.planned, d(50));
        assert_eq!(view.planned, d(450));
        assert_eq!(view.reserved, d(100));
    }

    #[test]
    fn purchase_after_early_cutoff_lands_in_the_next_month() {
        let periods: Vec<this_is_giedrius_types::report::closure::MonthPeriod> = vec![
            serde_json::from_value(serde_json::json!({
                "month": "2026-09-01",
                "starts_at": "2026-09-01T00:00:00+00:00",
                "cutoff_at": "2026-09-30T09:00:00Z",
            }))
            .unwrap(),
        ];
        let bought: Zoned = "2026-09-30T11:00:00+00:00[UTC]".parse().unwrap();
        let now: Zoned = "2026-09-30T12:00:00+00:00[UTC]".parse().unwrap();
        let resolver = PeriodResolver::new(
            &periods,
            HashMap::from([("late".to_owned(), bought.timestamp())]),
            TimeZone::UTC,
        );
        let october = resolver.current(&now);
        assert_eq!(october, date(2026, 10, 1));
        let purchase = Tx {
            occurred_at: bought,
            ..tx("late", "5")
        };
        let mappings = mappings();
        let fixed_ids = HashSet::new();
        let plan = default_budget(october, &Currency::eur());
        for start in [None, Some(resolver.period_start_date(october))] {
            let budget = monthly_budget(
                &plan,
                &empty_subscriptions(),
                start,
                &BudgetInputs {
                    transactions: std::slice::from_ref(&purchase),
                    mappings: &mappings,
                    now: &now,
                    fixed_ids: &fixed_ids,
                    payments: &[],
                    resolver: Some(&resolver),
                    current_month: Some(october),
                    events: &[],
                },
            );
            assert_eq!(budget.groups[0].spent, d(5));
            if start.is_some() {
                assert_eq!(budget.groups[0].elapsed_days, 1);
                assert_eq!(budget.groups[0].daily_spending, [d(5)]);
            }
        }
    }

    #[test]
    fn estimates_join_the_fixed_and_unplanned_rows() {
        let mut budgets = [
            report(None, &[with_category(tx("odd", "7"), None)], &[], &[]),
            report(
                Some(default_budget(date(2026, 10, 1), &Currency::eur())),
                &[],
                &[],
                &[],
            ),
        ];
        let bill = |due_on: &str, paid_this_month| PredictedBill {
            category: "NS".into(),
            account_id: "daily".into(),
            amount: d(40),
            due_on: due_on.into(),
            paid_this_month,
            method: "Average of the last 3 months".into(),
            history: Vec::new(),
        };
        apply_estimates(
            &mut budgets,
            month(),
            |_| d(60),
            &[bill("2026-09-20", false), bill("2026-10-20", true)],
            "EUR",
        );
        let [september, october] = &budgets;
        assert_eq!(september.fixed.planned, d(40));
        assert_eq!(september.fixed.remaining, d(40));
        assert_eq!(september.fixed.expected.len(), 1);
        assert_eq!(september.unplanned.planned, d(67));
        assert_eq!(september.unplanned.remaining, d(60));
        assert_eq!(september.planned, d(400 + 40 + 67));
        assert_eq!(october.fixed.planned, d(40));
        assert_eq!(october.unplanned.planned, d(0));
        assert!(october.unplanned.expected.is_empty());
    }

    #[test]
    fn owner_prefers_purchase_then_category_then_group() {
        let mut plan = default_budget(month(), &Currency::eur());
        plan.groups.push(BudgetGroup {
            categories: vec!["Jumbo".into()],
            transaction_ids: vec!["t1".into()],
            ..extra_group("special", 10)
        });
        let owner = |c, g, t| budget_owner(&plan.groups, c, g, t);
        assert_eq!(
            owner(Some("Lidl"), Some("Groceries"), Some("t1")),
            Some("special")
        );
        assert_eq!(
            owner(Some("Jumbo"), Some("Groceries"), None),
            Some("special")
        );
        assert_eq!(
            owner(Some("Lidl"), Some("Groceries"), None),
            Some("groceries")
        );
        assert_eq!(owner(Some("Lidl"), None, None), None);
        assert!(
            default_budget(month(), &Currency::new("USD"))
                .groups
                .is_empty()
        );
    }

    fn saved(month: &str, amount: i64) -> BudgetPlan {
        BudgetPlan {
            month: month.into(),
            currency: Currency::eur(),
            revision: 3,
            groups: vec![group(
                "food-out",
                "Food & drinks out",
                amount,
                &["Eating out"],
            )],
        }
    }

    #[test]
    fn a_month_without_a_plan_uses_the_latest_earlier_one() {
        let plans = [saved("2026-09-01", 250), saved("2026-11-01", 430)];
        let dec = plan_for(&plans, date(2026, 12, 1), &Currency::eur());
        assert_eq!((dec.month.as_str(), dec.revision), ("2026-12-01", 0));
        assert_eq!(dec.groups[0].amount, Decimal::from(430));
        // The month's own plan wins, untouched.
        assert_eq!(
            plan_for(&plans, date(2026, 11, 1), &Currency::eur()).revision,
            3
        );
        // A later plan never flows backwards.
        assert_eq!(
            plan_for(&plans, date(2026, 10, 1), &Currency::eur()).groups[0].amount,
            Decimal::from(250)
        );
    }

    #[test]
    fn no_earlier_plan_falls_back_to_the_default() {
        let plans = [saved("2026-11-01", 430)];
        assert_eq!(
            plan_for(&plans, date(2026, 10, 1), &Currency::eur()),
            default_budget(date(2026, 10, 1), &Currency::eur())
        );
        assert!(
            plan_for(&plans, date(2026, 12, 1), &Currency::new("USD"))
                .groups
                .is_empty()
        );
    }
}
