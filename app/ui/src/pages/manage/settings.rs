//! Manage → Settings: owner preferences with preview, apply, history and
//! rollback (personal-site `owner-operations.tsx`, "Settings"), plus the app
//! update panel, the forecast model and the local data facts.

use leptos::html::Input as InputElement;
use leptos::prelude::*;
use serde::Serialize;
use this_is_giedrius_types::gateway::OwnerSettings;
use this_is_giedrius_types::manage::{
    ManageWorkspace, SettingsApply, SettingsForm, SettingsPreview,
};
use this_is_giedrius_types::{ForecastModelStatus, UpdateStatus};

use super::ui::{
    DETAILS, FIELDSET, Ops, PREVIEW, SUMMARY, frame, load_workspace, local_date, with_workspace,
    workspace_loaded,
};
use crate::api::{NoArgs, load};
use crate::ds::patterns::{
    ACTIONS, CHECK_SLOT, DD, DD_NUM, Disclosure, HINT, MUTED, OPTION_SPACED, SECRET_FORM,
    SETTINGS_GRID, STATUS_LIST, STATUS_NOTE, SUBSECTION, SUBSTACK, TITLE, TITLE_BLOCK,
};
use crate::ds::{
    Button, CONTROL, Card, CardTitle, Checkbox, Eyebrow, Field, Heading, Help, Input, Select, Size,
    TABLE, TABLE_CONTAINER, TCELL, TH, TROW, Variant, cn,
};
use crate::layout::{Initial, PageView, PanelDef};
use crate::{format, state};

fn label(key: &str) -> &str {
    match key {
        "timezone" => "Timezone",
        "payday_day" => "Monthly payday",
        "monthly_salary_eur" => "Monthly salary (EUR)",
        "salary_account_id" => "Salary account",
        "hourly_rate_eur" => "Hourly rate, gross (EUR)",
        "contract_hours_week" => "Contract hours a week",
        "overtime_tax_percent" => "Tax on extra pay (%)",
        "safety_buffer_eur" => "Safety buffer (EUR)",
        "evaluation_hour" => "Evaluation hour",
        "notifications_enabled" => "Desktop notifications",
        "heads_up_spent_ratio" => "Heads-up spent ratio",
        "heads_up_pace_ratio" => "Heads-up pace ratio",
        "heads_up_cooldown_hours" => "Heads-up cooldown (hours)",
        "warning_cooldown_hours" => "Warning cooldown (hours)",
        "critical_cooldown_hours" => "Critical cooldown (hours)",
        "forecast_excluded_categories" => "Not part of everyday spending",
        "predicted_bill_categories" => "Bills predicted from past months",
        "policy_version" => "Policy version",
        other => other,
    }
}

/// Every setting as the site printed it: `String(value ?? "Not configured")`.
fn values(s: &OwnerSettings) -> Vec<(&'static str, String)> {
    let or = |v: Option<String>| v.unwrap_or_else(|| "Not configured".into());
    vec![
        ("policy_version", s.policy_version.clone()),
        ("timezone", s.timezone.clone()),
        ("evaluation_hour", s.evaluation_hour.to_string()),
        ("notifications_enabled", s.notifications_enabled.to_string()),
        (
            "savings_goal_contributions_enabled",
            s.savings_goal_contributions_enabled.to_string(),
        ),
        ("payday_day", or(s.payday_day.map(|d| d.to_string()))),
        (
            "monthly_salary_eur",
            or(s.monthly_salary_eur.map(|d| d.to_string())),
        ),
        ("salary_account_id", or(s.salary_account_id.clone())),
        (
            "hourly_rate_eur",
            or(s.hourly_rate_eur.map(|d| d.to_string())),
        ),
        (
            "contract_hours_week",
            or(s.contract_hours_week.map(|d| d.to_string())),
        ),
        (
            "overtime_tax_percent",
            or(s.overtime_tax_percent.map(|d| d.to_string())),
        ),
        ("safety_buffer_eur", s.safety_buffer_eur.to_string()),
        ("heads_up_spent_ratio", s.heads_up_spent_ratio.to_string()),
        ("heads_up_pace_ratio", s.heads_up_pace_ratio.to_string()),
        (
            "heads_up_cooldown_hours",
            s.heads_up_cooldown_hours.to_string(),
        ),
        (
            "warning_cooldown_hours",
            s.warning_cooldown_hours.to_string(),
        ),
        (
            "critical_cooldown_hours",
            s.critical_cooldown_hours.to_string(),
        ),
        (
            "forecast_excluded_categories",
            s.forecast_excluded_categories.join(","),
        ),
        (
            "predicted_bill_categories",
            s.predicted_bill_categories.join(","),
        ),
    ]
}

/// The form's fields as typed.
#[derive(Clone, Copy, Debug)]
struct Draft {
    payday: RwSignal<String>,
    salary: RwSignal<String>,
    hourly_rate: RwSignal<String>,
    contract_hours: RwSignal<String>,
    overtime_tax: RwSignal<String>,
    buffer: RwSignal<String>,
    excluded: RwSignal<String>,
    predicted: RwSignal<String>,
    salary_account: RwSignal<String>,
    timezone: RwSignal<String>,
    hour: RwSignal<String>,
    notifications: RwSignal<bool>,
    spent_ratio: RwSignal<String>,
    pace_ratio: RwSignal<String>,
    heads_up_hours: RwSignal<String>,
    warning_hours: RwSignal<String>,
    critical_hours: RwSignal<String>,
}

impl Draft {
    fn new() -> Self {
        let s = || RwSignal::new(String::new());
        Self {
            payday: s(),
            salary: s(),
            hourly_rate: s(),
            contract_hours: s(),
            overtime_tax: s(),
            buffer: s(),
            excluded: s(),
            predicted: s(),
            salary_account: s(),
            timezone: s(),
            hour: s(),
            notifications: RwSignal::new(false),
            spent_ratio: s(),
            pace_ratio: s(),
            heads_up_hours: s(),
            warning_hours: s(),
            critical_hours: s(),
        }
    }

    fn fill(self, s: &OwnerSettings) {
        self.payday
            .set(s.payday_day.map(|d| d.to_string()).unwrap_or_default());
        self.salary.set(
            s.monthly_salary_eur
                .map(|d| d.to_string())
                .unwrap_or_default(),
        );
        let text = |v: Option<rust_decimal::Decimal>| v.map(|d| d.to_string()).unwrap_or_default();
        self.hourly_rate.set(text(s.hourly_rate_eur));
        self.contract_hours.set(text(s.contract_hours_week));
        self.overtime_tax.set(text(s.overtime_tax_percent));
        self.buffer.set(s.safety_buffer_eur.to_string());
        self.excluded.set(s.forecast_excluded_categories.join(", "));
        self.predicted.set(s.predicted_bill_categories.join(", "));
        self.salary_account
            .set(s.salary_account_id.clone().unwrap_or_default());
        self.timezone.set(s.timezone.clone());
        self.hour.set(s.evaluation_hour.to_string());
        self.notifications.set(s.notifications_enabled);
        self.spent_ratio.set(s.heads_up_spent_ratio.to_string());
        self.pace_ratio.set(s.heads_up_pace_ratio.to_string());
        self.heads_up_hours
            .set(s.heads_up_cooldown_hours.to_string());
        self.warning_hours.set(s.warning_cooldown_hours.to_string());
        self.critical_hours
            .set(s.critical_cooldown_hours.to_string());
    }

    fn form(self) -> SettingsForm {
        SettingsForm {
            timezone: self.timezone.get_untracked(),
            evaluation_hour: self.hour.get_untracked(),
            notifications_enabled: self.notifications.get_untracked(),
            payday_day: self.payday.get_untracked(),
            monthly_salary_eur: self.salary.get_untracked(),
            salary_account_id: self.salary_account.get_untracked(),
            hourly_rate_eur: self.hourly_rate.get_untracked(),
            contract_hours_week: self.contract_hours.get_untracked(),
            overtime_tax_percent: self.overtime_tax.get_untracked(),
            safety_buffer_eur: self.buffer.get_untracked(),
            heads_up_spent_ratio: self.spent_ratio.get_untracked(),
            heads_up_pace_ratio: self.pace_ratio.get_untracked(),
            heads_up_cooldown_hours: self.heads_up_hours.get_untracked(),
            warning_cooldown_hours: self.warning_hours.get_untracked(),
            critical_cooldown_hours: self.critical_hours.get_untracked(),
            forecast_excluded_categories: self
                .excluded
                .get_untracked()
                .split(',')
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .collect(),
            predicted_bill_categories: self
                .predicted
                .get_untracked()
                .split(',')
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .collect(),
        }
    }
}

#[derive(Serialize)]
struct FormArgs {
    form: SettingsForm,
}

#[derive(Serialize)]
struct ApplyArgs {
    apply: SettingsApply,
}

#[derive(Serialize)]
struct RollbackArgs {
    revision: i64,
}

#[component]
pub fn Settings() -> impl IntoView {
    let ops = Ops::new();
    let retry = RwSignal::new(0_u32);
    let workspace = load_workspace(retry);
    let draft = Draft::new();
    let preview = RwSignal::new(None::<SettingsPreview>);
    let rollback = RwSignal::new(None::<i64>);
    Effect::new(move |_| {
        if let Some(Ok(ws)) = workspace.data.get() {
            draft.fill(&ws.settings);
        }
    });
    provide_context(Page {
        ops,
        draft,
        preview,
        rollback,
    });
    frame(
        ops,
        workspace,
        retry,
        view! { <PageView tab="manage" tab_name="Manage" page=PAGE /> },
    )
}

/// The Settings screen's state, for its preferences panel.
#[derive(Clone, Copy)]
struct Page {
    ops: Ops,
    draft: Draft,
    preview: RwSignal<Option<SettingsPreview>>,
    rollback: RwSignal<Option<i64>>,
}

const PAGE: &str = "manage.settings";

pub const PANELS: &[PanelDef] = &[
    PanelDef {
        id: "manage.settings.preferences",
        title: "Finance preferences",
        page: PAGE,
        movable: false,
        initial: Initial::Open,
        half: false,
        render: || {
            let p = expect_context::<Page>();
            with_workspace(move |ws| {
                view! { <SettingsCard ws=ws ops=p.ops draft=p.draft preview=p.preview rollback=p.rollback /> }
            })
        },
        summary: None,
        shown: Some(workspace_loaded),
    },
    PanelDef {
        id: "manage.settings.email",
        title: "Daily spending email",
        page: PAGE,
        movable: false,
        initial: Initial::Folded,
        half: false,
        render: || super::email::EmailCard().into_any(),
        summary: None,
        shown: None,
    },
    PanelDef {
        id: "manage.settings.push",
        title: "Phone notifications",
        page: PAGE,
        movable: false,
        initial: Initial::Folded,
        half: false,
        render: || super::push::PushCard().into_any(),
        summary: None,
        shown: None,
    },
    PanelDef {
        id: "manage.settings.brief",
        title: "Daily voice brief",
        page: PAGE,
        movable: false,
        initial: Initial::Folded,
        half: false,
        render: || super::brief::BriefCard().into_any(),
        summary: None,
        shown: None,
    },
    PanelDef {
        id: "manage.settings.avoidable",
        title: "Avoidable spending",
        page: PAGE,
        movable: false,
        initial: Initial::Folded,
        half: false,
        render: || super::nudges::AvoidableCard().into_any(),
        summary: None,
        shown: None,
    },
    PanelDef {
        id: "manage.settings.timing",
        title: "When you buy",
        page: PAGE,
        movable: false,
        initial: Initial::Folded,
        half: false,
        render: || super::nudges::TimingCard().into_any(),
        summary: None,
        shown: None,
    },
    PanelDef {
        id: "manage.settings.ai",
        title: "AI (Mistral)",
        page: PAGE,
        movable: false,
        initial: Initial::Folded,
        half: false,
        render: || super::ai::AiSuggestions().into_any(),
        summary: None,
        shown: None,
    },
    PanelDef {
        id: "manage.settings.data",
        title: "Local data",
        page: PAGE,
        movable: false,
        initial: Initial::Folded,
        half: false,
        render: || with_workspace(|ws| view! { <LocalData ws=ws /> }),
        summary: None,
        shown: Some(workspace_loaded),
    },
    PanelDef {
        id: "manage.settings.forecast",
        title: "Forecast model",
        page: PAGE,
        movable: false,
        initial: Initial::Folded,
        half: false,
        render: || ForecastModel().into_any(),
        summary: None,
        shown: None,
    },
    PanelDef {
        id: "manage.settings.updates",
        title: "Updates",
        page: PAGE,
        movable: false,
        initial: Initial::Folded,
        half: false,
        render: || Updates().into_any(),
        summary: None,
        shown: None,
    },
];

#[component]
fn SettingsCard(
    ws: ManageWorkspace,
    ops: Ops,
    draft: Draft,
    preview: RwSignal<Option<SettingsPreview>>,
    rollback: RwSignal<Option<i64>>,
) -> impl IntoView {
    let app = state();
    let busy = ops.busy;
    let categories = app.report.data.with_untracked(|report| {
        let mut names: Vec<String> = report
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .flat_map(|r| r.category_catalog.entries.iter().map(|e| e.name.clone()))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    });
    let (excluded_options, predicted_options) = (categories.clone(), categories);
    let notifications_available = ws.notifications_available;
    let mut accounts = vec![(String::new(), "Not set".to_owned())];
    accounts.extend(
        ws.accounts
            .iter()
            .map(|a| (a.account_id.clone(), a.name.clone())),
    );
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        ops.run(
            "preview_settings",
            FormArgs { form: draft.form() },
            move |p: SettingsPreview| preview.set(Some(p)),
        );
    };
    let thresholds = [
        ("heads_up_spent_ratio", draft.spent_ratio, "0", "1", "0.01"),
        (
            "heads_up_pace_ratio",
            draft.pace_ratio,
            "0.01",
            "10",
            "0.01",
        ),
        (
            "heads_up_cooldown_hours",
            draft.heads_up_hours,
            "1",
            "744",
            "1",
        ),
        (
            "warning_cooldown_hours",
            draft.warning_hours,
            "1",
            "744",
            "1",
        ),
        (
            "critical_cooldown_hours",
            draft.critical_hours,
            "1",
            "744",
            "1",
        ),
    ];
    let revision_count = ws.revisions.len();
    let revisions = ws.revisions.clone();
    view! {
        <Card>
            <Eyebrow level=Heading::P>"SETTINGS"</Eyebrow>
            <CardTitle level=Heading::H2 class="mt-1">"Finance preferences"</CardTitle>
            // Any edit invalidates the previewed change, as in the site.
            <form on:submit=submit on:input=move |_| preview.set(None)>
                <fieldset disabled=move || busy.get() class=FIELDSET>
                    <div class=SETTINGS_GRID>
                        <Field label="Usual monthly payday" id="set-payday" hint="Shorter months use their final day.">
                            <Input id="set-payday" value=draft.payday kind="number" min="1" max="31" placeholder="Not configured" />
                        </Field>
                        <Field label="Monthly salary (EUR)" id="set-salary" hint="Expected income each payday; credited only when imported.">
                            <Input id="set-salary" value=draft.salary kind="number" min="0.01" step="0.01" />
                        </Field>
                        <Field label="Hourly rate, gross (EUR)" id="set-hourly-rate" hint="From your payslip. Overtime is counted at this rate: holiday pay is in it and there is no premium.">
                            <Input id="set-hourly-rate" value=draft.hourly_rate kind="number" min="0.01" step="0.01" placeholder="Not configured" />
                        </Field>
                        <Field label="Contract hours a week" id="set-contract-hours" hint="Overtime is offered up to an average week of 48 hours.">
                            <Input id="set-contract-hours" value=draft.contract_hours kind="number" min="1" max="60" step="0.25" placeholder="Not configured" />
                        </Field>
                        <Field label="Tax on extra pay (%)" id="set-overtime-tax" hint="What is withheld from pay on top of your salary: the special rate on your payslip (Variant BT), its two parts added up.">
                            <Input id="set-overtime-tax" value=draft.overtime_tax kind="number" min="0" max="99.99" step="0.01" placeholder="Not configured" />
                        </Field>
                        <Field label="Safety buffer (EUR)" id="set-buffer" hint="Kept on your spending accounts before month closure suggests saving the rest.">
                            <Input id="set-buffer" value=draft.buffer kind="number" min="0" step="0.01" />
                        </Field>
                        <Field
                            label="Not part of everyday spending"
                            id="set-excluded"
                            hint="Categories of fixed or planned costs the everyday spending forecast leaves out."
                            class="col-span-full"
                        >
                            <crate::ds::MultiSelect id="set-excluded" label="Not part of everyday spending" value=draft.excluded options=excluded_options />
                        </Field>
                        <Field
                            label="Bills predicted from past months"
                            id="set-predicted"
                            hint="Categories paid like a bill whose amount varies; the plan sets their next payment aside."
                            class="col-span-full"
                        >
                            <crate::ds::MultiSelect id="set-predicted" label="Bills predicted from past months" value=draft.predicted options=predicted_options />
                        </Field>
                        <Field label="Salary account" id="set-salary-account" hint="The account your salary is paid into.">
                            <Select id="set-salary-account" value=draft.salary_account options=Signal::derive(move || accounts.clone()) />
                        </Field>
                        <Field label="Timezone" id="set-timezone">
                            <Input id="set-timezone" value=draft.timezone />
                        </Field>
                        <Field label="Evaluation hour" id="set-hour">
                            <Input id="set-hour" value=draft.hour kind="number" min="0" max="23" />
                        </Field>
                    </div>
                    <label class=OPTION_SPACED>
                        <span class=CHECK_SLOT>
                            <Checkbox
                                checked=Signal::derive(move || draft.notifications.get())
                                disabled=Signal::derive(move || !notifications_available || busy.get())
                                on_change=Callback::new(move |v| {
                                    draft.notifications.set(v);
                                    preview.set(None);
                                })
                            />
                        </span>
                        <span>
                            "Desktop notifications "
                            {if notifications_available {
                                "— alerts about savings goals as macOS notifications"
                            } else {
                                "— delivery is not installed"
                            }}
                        </span>
                    </label>
                    <Disclosure class=cn([DETAILS, "mb-5"]) summary_class=SUMMARY summary="Alert thresholds & cooldowns">
                        <div class=SETTINGS_GRID>
                            {thresholds
                                .into_iter()
                                .map(|(key, value, min, max, step)| {
                                    let id = format!("set-{key}");
                                    view! {
                                        <Field label=label(key) id=id.clone()>
                                            <Input id=id value=value kind="number" min=min max=max step=step />
                                        </Field>
                                    }
                                })
                                .collect_view()}
                        </div>
                        <Help text="Higher-severity alerts use shorter cooldowns." />
                    </Disclosure>
                    <Button submit=true variant=Variant::Secondary disabled=Signal::derive(move || busy.get())>
                        {move || if busy.get() { "Working…" } else { "Review changes" }}
                    </Button>
                </fieldset>
            </form>
            {move || {
                preview
                    .get()
                    .map(|p| {
                        let before = values(&p.before);
                        let rows = values(&p.after)
                            .into_iter()
                            .zip(before)
                            .map(|((key, after), (_, before))| {
                                view! {
                                    <tr class=TROW>
                                        <td class=TCELL>{label(key).to_owned()}</td>
                                        <td class=cn([TCELL, "text-fg-muted"])>{before}</td>
                                        <td class=TCELL>{after}</td>
                                    </tr>
                                }
                            })
                            .collect_view();
                        let apply = SettingsApply {
                            token: p.token.clone(),
                            settings: p.after.clone(),
                        };
                        view! {
                            <div class=cn([PREVIEW, "mt-5"])>
                                <h3 class=TITLE>"Review changes"</h3>
                                <div class=TABLE_CONTAINER tabindex="0" role="region" aria-label="Settings changes">
                                    <table class=TABLE data-density="sm">
                                        <thead class="text-left">
                                            <tr>
                                                <th class=TH>"Setting"</th>
                                                <th class=TH>"Before"</th>
                                                <th class=TH>"After"</th>
                                            </tr>
                                        </thead>
                                        <tbody>{rows}</tbody>
                                    </table>
                                </div>
                                <div class=ACTIONS>
                                    <Button
                                        disabled=Signal::derive(move || busy.get())
                                        on_click=Callback::new(move |_| {
                                            ops.run(
                                                "apply_settings",
                                                ApplyArgs { apply: apply.clone() },
                                                move |_: i64| {
                                                    preview.set(None);
                                                    ops.notice.set("Owner settings applied.".into());
                                                    app.refresh();
                                                },
                                            );
                                        })
                                    >
                                        "Save changes"
                                    </Button>
                                    <Button
                                        variant=Variant::Ghost
                                        disabled=Signal::derive(move || busy.get())
                                        on_click=Callback::new(move |_| preview.set(None))
                                    >
                                        "Cancel"
                                    </Button>
                                </div>
                            </div>
                        }
                    })
            }}
            <Disclosure class=cn([DETAILS, "mt-5 pb-0"]) summary_class=SUMMARY summary=format!("Previous settings ({revision_count})")>
                {if revisions.is_empty() {
                    view! { <p class="pt-3 text-sm">"No saved revisions."</p> }.into_any()
                } else {
                    revisions
                        .into_iter()
                        .map(|r| {
                            let id = r.revision_id;
                            view! {
                                <div class="flex flex-wrap items-center justify-between gap-4 border-b border-line py-4 text-sm last:border-b-0">
                                    <span class="flex flex-wrap gap-x-3">
                                        <span class="tabular-nums">{format!("#{id}")}</span>
                                        <span>{local_date(Some(&r.applied_at))}</span>
                                        {r.rolled_back_at.is_some().then(|| view! { <span class="text-fg-muted">"Rolled back"</span> })}
                                    </span>
                                    {r
                                        .active
                                        .then(|| {
                                            view! {
                                                <Button
                                                    size=Size::Sm
                                                    variant=Variant::Secondary
                                                    disabled=Signal::derive(move || busy.get())
                                                    on_click=Callback::new(move |_| rollback.set(Some(id)))
                                                >
                                                    "Review rollback"
                                                </Button>
                                            }
                                        })}
                                    {move || {
                                        (rollback.get() == Some(id))
                                            .then(|| {
                                                view! {
                                                    <div class=cn([PREVIEW, "w-full"])>
                                                        <p class="text-sm">"Restore these settings?"</p>
                                                        <div class=ACTIONS>
                                                            <Button
                                                                disabled=Signal::derive(move || busy.get())
                                                                on_click=Callback::new(move |_| {
                                                                    ops.run(
                                                                        "rollback_settings",
                                                                        RollbackArgs { revision: id },
                                                                        move |(): ()| {
                                                                            rollback.set(None);
                                                                            preview.set(None);
                                                                            ops.notice.set("Settings restored.".into());
                                                                            app.refresh();
                                                                        },
                                                                    );
                                                                })
                                                            >
                                                                "Confirm rollback"
                                                            </Button>
                                                            <Button
                                                                variant=Variant::Ghost
                                                                disabled=Signal::derive(move || busy.get())
                                                                on_click=Callback::new(move |_| rollback.set(None))
                                                            >
                                                                "Cancel"
                                                            </Button>
                                                        </div>
                                                    </div>
                                                }
                                            })
                                    }}
                                </div>
                            }
                        })
                        .collect_view()
                        .into_any()
                }}
            </Disclosure>
        </Card>
    }
}

/// Where the data lives and what it covers.
#[component]
fn LocalData(ws: ManageWorkspace) -> impl IntoView {
    let covers = match (&ws.first_date, &ws.last_date) {
        (Some(a), Some(b)) => format!("{} – {}", format::date(a), format::date(b)),
        _ => "—".to_owned(),
    };
    let facts = [
        ("Transactions", format::count(ws.transactions)),
        ("Covers", covers),
        (
            "Last import",
            local_date(ws.last_import.as_ref().map(|r| r.finished_at.as_str())),
        ),
        ("Last write", local_date(ws.last_write.as_deref())),
    ];
    view! {
        <Card>
            <Eyebrow level=Heading::P>"THIS MAC"</Eyebrow>
            <CardTitle level=Heading::H2 class="mt-1">"Local data"</CardTitle>
            <dl class="mt-5 grid gap-4 sm:grid-cols-2 md:grid-cols-4">
                {facts
                    .into_iter()
                    .map(|(term, value)| {
                        view! {
                            <div>
                                <dt class=HINT>{term}</dt>
                                <dd class=DD_NUM>{value}</dd>
                            </div>
                        }
                    })
                    .collect_view()}
            </dl>
            <Help text="Stored at ~/Library/Application Support/this-is-giedrius/finance.sqlite3. Everything stays on this Mac; the app backs the file up before the first change of each session." />
        </Card>
    }
}

#[derive(Serialize)]
struct TokenArgs {
    token: String,
}

/// Gigabytes with one decimal, for the model download.
fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// The daily forecast's TimesFM model: whether it is on this Mac, and a
/// download from Hugging Face on the owner's click.
#[component]
fn ForecastModel() -> impl IntoView {
    let changed = RwSignal::new(0_u32);
    let status = load::<ForecastModelStatus, _>("forecast_model_status", move || {
        changed.track();
        NoArgs {}
    });
    // The backend announces download progress and finished runs.
    let on_change = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
        changed.try_update(|n| *n += 1);
    });
    crate::api::listen("forecast-model", &on_change);
    on_change.forget();

    let ops = Ops::new();
    let busy = ops.busy;
    let download = move |_| {
        ops.run("download_forecast_model", NoArgs {}, move |(): ()| {
            changed.update(|n| *n += 1);
        });
    };
    let body = move |s: ForecastModelStatus| {
        let mut last_run = None;
        let line = if let Some(received) = s.downloading {
            let share = received.saturating_mul(100) / s.download_bytes.max(1);
            format!(
                "Downloading… {share}% ({} of {})",
                gigabytes(received),
                gigabytes(s.download_bytes)
            )
        } else if s.running {
            "Computing forecasts in the background…".to_owned()
        } else if s.available {
            let place = match s.source.as_deref() {
                Some("huggingface") => "Found in the Hugging Face cache",
                _ => "Downloaded to this Mac",
            };
            last_run = s.last_run_seconds.map(|seconds| format!("{seconds:.1} s"));
            place.to_owned()
        } else {
            "Not on this Mac: forecasts use the simple baselines.".to_owned()
        };
        let failed = s.error.is_some();
        let offer = !s.available && s.downloading.is_none();
        view! {
            <dl class=STATUS_LIST>
                <div>
                    <dt class=HINT>"Model"</dt>
                    <dd class=DD>"TimesFM 3.0"</dd>
                </div>
                <div class="sm:col-span-2">
                    <dt class=HINT>"Status"</dt>
                    <dd class=DD_NUM>{line}</dd>
                </div>
                {last_run.map(|t| view! {
                    <div>
                        <dt class=HINT>"Last run took"</dt>
                        <dd class=DD_NUM>{t}</dd>
                    </div>
                })}
            </dl>
            {s.error.map(|e| {
                view! { <p class=cn([SUBSECTION, if failed { "text-negative-fg" } else { "" }])>{format!("Last attempt failed: {e}")}</p> }
            })}
            {offer.then(|| {
                view! {
                    <div class=SUBSTACK>
                        <p class=MUTED>
                            {format!(
                                "Google's time-series model forecasts daily spending, group month-end totals and the three-month outlook; each is kept only where it beats the simple baseline on your own history. The download is {} from Hugging Face (google/timesfm-3.0-pytorch); it runs on this Mac only.",
                                gigabytes(s.download_bytes),
                            )}
                        </p>
                        <div>
                            <Button disabled=Signal::derive(move || busy.get()) on_click=Callback::new(download)>
                                "Download model"
                            </Button>
                        </div>
                    </div>
                }
            })}
        }
    };
    view! {
        <Card>
            <Eyebrow level=Heading::P>"FORECASTS"</Eyebrow>
            <CardTitle level=Heading::H2 class="mt-1">"Forecast model"</CardTitle>
            {move || match status.data.get() {
                None => view! { <p class=STATUS_NOTE>"Checking the model…"</p> }.into_any(),
                Some(Err(e)) => {
                    view! { <p class=STATUS_NOTE>{format!("The model is not available here ({e}).")}</p> }
                        .into_any()
                }
                Some(Ok(s)) => body(s).into_any(),
            }}
            {move || {
                let e = ops.error.get();
                (!e.is_empty()).then(|| view! { <p role="alert" class=cn([super::ui::ERROR, "mt-4"])>{e}</p> })
            }}
        </Card>
    }
}

/// App updates from the GitHub releases (moved from the old Data screen).
#[component]
fn Updates() -> impl IntoView {
    let changed = RwSignal::new(0_u32);
    let updates = load::<UpdateStatus, _>("update_status", move || {
        changed.track();
        NoArgs {}
    });
    // The backend announces every change in update state (check, install…).
    let on_change = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
        changed.try_update(|n| *n += 1);
    });
    crate::api::listen("update-status", &on_change);
    on_change.forget();

    let ops = Ops::new();
    let act = move |cmd: &'static str| {
        ops.run(cmd, NoArgs {}, move |(): ()| {
            changed.update(|n| *n += 1);
        });
    };
    let token_input = NodeRef::<InputElement>::new();
    let save_token = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let Some(el) = token_input.get() else { return };
        let token = el.value();
        el.set_value("");
        ops.run("set_release_token", TokenArgs { token }, move |(): ()| {
            changed.update(|n| *n += 1);
        });
    };
    let busy = ops.busy;
    let body = move |u: UpdateStatus| {
        let checked = (u.available.is_none() && u.error.is_none() && !u.installing && !u.checking)
            .then(|| u.last_checked.clone())
            .flatten();
        let status_line = if u.installing {
            "Installing… the app restarts when done.".to_owned()
        } else if u.checking {
            "Checking for updates…".to_owned()
        } else if let Some(e) = &u.error {
            format!("Last check failed: {e}")
        } else if u.available.is_some() {
            "An update is ready.".to_owned()
        } else if u.last_checked.is_some() {
            "Up to date".to_owned()
        } else {
            "Not checked yet.".to_owned()
        };
        let failed = u.error.is_some();
        let (installing, checking) = (u.installing, u.checking);
        view! {
            <dl class=STATUS_LIST>
                <div>
                    <dt class=HINT>"Installed version"</dt>
                    <dd class=DD_NUM>{u.current_version.clone()}</dd>
                </div>
                <div class="sm:col-span-2">
                    <dt class=HINT>"Status"</dt>
                    <dd class=cn([DD, if failed { "text-negative-fg" } else { "" }])>{status_line}</dd>
                </div>
                {checked.map(|t| view! {
                    <div>
                        <dt class=HINT>"Last checked"</dt>
                        <dd class=DD_NUM>{t}</dd>
                    </div>
                })}
            </dl>
            {u
                .available
                .clone()
                .map(|a| {
                    view! {
                        <div class=cn([PREVIEW, "mt-5 sm:grid-cols-[1fr_auto] sm:items-center"])>
                            <div class=TITLE_BLOCK>
                                <strong class="font-semibold">
                                    {format!("Version {} is available", a.version)}
                                    {a.date.map(|d| view! { <span class="ml-2 font-normal text-fg-muted">{format::date(&d)}</span> })}
                                </strong>
                                {a.notes.filter(|n| !n.trim().is_empty()).map(|n| view! { <p class="whitespace-pre-line text-sm text-fg-muted">{n}</p> })}
                            </div>
                            <Button
                                disabled=Signal::derive(move || busy.get() || installing)
                                on_click=Callback::new(move |_| act("install_update"))
                            >
                                "Install and restart"
                            </Button>
                        </div>
                    }
                })}
            {if u.token_set {
                view! {
                    <div class="mt-5 flex flex-wrap items-center gap-2">
                        <Button
                            variant=Variant::Secondary
                            size=Size::Sm
                            disabled=Signal::derive(move || busy.get() || checking)
                            on_click=Callback::new(move |_| act("check_for_updates"))
                        >
                            "Check now"
                        </Button>
                        <Button
                            variant=Variant::Ghost
                            size=Size::Sm
                            disabled=Signal::derive(move || busy.get())
                            on_click=Callback::new(move |_| act("forget_release_token"))
                        >
                            "Remove release token"
                        </Button>
                    </div>
                }
                    .into_any()
            } else {
                view! {
                    <div class=SUBSTACK>
                        <p class=MUTED>
                            "Updates come from this app's GitHub releases. Paste a fine-grained GitHub token with read-only "
                            <em>"Contents"</em>
                            " access to the this-is-giedrius repository. It is kept privately on this Mac."
                        </p>
                        <form class=SECRET_FORM on:submit=save_token>
                            <input
                                node_ref=token_input
                                class=cn([CONTROL, "sm:max-w-sm"])
                                type="password"
                                autocomplete="off"
                                placeholder="github_pat_…"
                                aria-label="GitHub release token"
                            />
                            <Button submit=true disabled=Signal::derive(move || busy.get())>
                                "Save and check"
                            </Button>
                        </form>
                    </div>
                }
                    .into_any()
            }}
        }
    };
    view! {
        <Card>
            <Eyebrow level=Heading::P>"APP"</Eyebrow>
            <CardTitle level=Heading::H2 class="mt-1">"Updates"</CardTitle>
            {move || match updates.data.get() {
                None => view! { <p class=STATUS_NOTE>"Checking update state…"</p> }.into_any(),
                Some(Err(e)) => {
                    view! { <p class=STATUS_NOTE>{format!("Updates are not available here ({e}).")}</p> }
                        .into_any()
                }
                Some(Ok(u)) => body(u).into_any(),
            }}
            {move || {
                let e = ops.error.get();
                (!e.is_empty()).then(|| view! { <p role="alert" class=cn([super::ui::ERROR, "mt-4"])>{e}</p> })
            }}
        </Card>
    }
}
