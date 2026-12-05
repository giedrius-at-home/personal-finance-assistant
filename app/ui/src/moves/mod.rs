//! Move: what the owner eats, lifts and measures. The second app of "This
//! is Giedrius", built from Money's design system: the same header, tab bar
//! and flat sections, in the site's "personal" accent.

mod body;
mod food;
mod gym;
pub mod js;
mod plan;
mod today;

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::api;
use crate::ds::patterns::PHONE_TAB_BAR;
use crate::ds::{
    Eyebrow, Heading, Icon, Lucide, Size, TABS_LIST, TABS_TRIGGER, Variant, button_class, cn,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Today,
    Gym,
    Food,
    Body,
    Plan,
}

impl Tab {
    const ALL: [Self; 5] = [Self::Today, Self::Gym, Self::Food, Self::Body, Self::Plan];

    fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Gym => "Gym",
            Self::Food => "Food & drink",
            Self::Body => "Body",
            Self::Plan => "Plan & watch",
        }
    }
}

/// What every Move screen can reach.
#[derive(Clone, Copy, Debug)]
pub struct MoveState {
    pub tab: RwSignal<Tab>,
    /// Bumped after every write so screens reload their data.
    pub revision: RwSignal<u32>,
    /// Today on this device.
    pub today: StoredValue<String>,
}

pub fn state() -> MoveState {
    expect_context::<MoveState>()
}

/// Run a write: on success `done` gets the answer and every screen
/// reloads; a refusal shows in `error`.
pub fn send<T: DeserializeOwned + 'static>(
    cmd: &'static str,
    args: impl Serialize + 'static,
    error: RwSignal<Option<String>>,
    done: impl FnOnce(T) + 'static,
) {
    let revision = state().revision;
    spawn_local(async move {
        match api::invoke::<T>(cmd, &args).await {
            Ok(value) => {
                error.set(None);
                done(value);
                revision.update(|n| *n += 1);
            }
            Err(why) => error.set(Some(why)),
        }
    });
}

/// "12,5" or "12.5" as a number; blank is `None`.
pub fn number(text: &str) -> Result<Option<f64>, String> {
    let text = text.trim().replace(',', ".");
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .map(Some)
        .ok_or_else(|| format!("\"{text}\" is not a number."))
}

/// "Mon 1 Dec" for `YYYY-MM-DD` (the text itself when it is not a date).
pub fn day_label(date: &str) -> String {
    let parts: Vec<u32> = date.split('-').filter_map(|p| p.parse().ok()).collect();
    let [year, month, day] = parts[..] else {
        return date.to_owned();
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return date.to_owned();
    }
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    format!(
        "{} {day} {}",
        DAYS[weekday(year, month, day)],
        MONTHS[month as usize - 1]
    )
}

/// 0 = Monday (Sakamoto's method).
fn weekday(year: u32, month: u32, day: u32) -> usize {
    const T: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let sunday_zero = (y + y / 4 - y / 100 + y / 400 + T[month as usize - 1] + day) % 7;
    ((sunday_zero + 6) % 7) as usize
}

/// `date` moved by `days` (the same text back when it is not a date).
pub fn shift_day(date: &str, days: i64) -> String {
    let parts: Vec<i64> = date.split('-').filter_map(|p| p.parse().ok()).collect();
    let [y, m, d] = parts[..] else {
        return date.to_owned();
    };
    let (y, m, d) = civil(julian(y, m, d) + days);
    format!("{y:04}-{m:02}-{d:02}")
}

// Days since 1970-01-01 and back (Howard Hinnant's algorithms).
fn julian(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// A refused write, under the form that sent it.
#[component]
pub fn Refusal(error: RwSignal<Option<String>>) -> impl IntoView {
    move || {
        error
            .get()
            .map(|why| view! { <p role="alert" class=crate::ds::patterns::ERROR_LINE>{why}</p> })
    }
}

/// The Move app: header, tabs and the chosen screen.
#[component]
pub fn Move(on_home: Callback<()>) -> impl IntoView {
    let app = MoveState {
        tab: RwSignal::new(Tab::Today),
        revision: RwSignal::new(0),
        today: StoredValue::new(js::local_today()),
    };
    provide_context(app);
    view! {
        <div class="app-surface h-full overflow-y-auto font-sans text-fg">
            <div class="fixed inset-x-0 top-0 z-40 hidden h-10 [.glass_&]:block" data-tauri-drag-region=""></div>
            <div class="w-full min-w-0 px-4 pb-[calc(3rem+env(safe-area-inset-bottom))] pt-[calc(3rem+env(safe-area-inset-top))] sm:px-8 sm:pt-[calc(3.5rem+env(safe-area-inset-top))] xl:px-12">
                <div class="mb-6 flex items-start justify-between gap-4 sm:mb-7 sm:items-center" data-tauri-drag-region="">
                    <div class="min-w-0" data-tauri-drag-region="">
                        <Eyebrow level=Heading::P>"Move"</Eyebrow>
                        <h1 class="mt-1.5 text-display font-semibold leading-none tracking-tight">"Your body"</h1>
                        <p class="mt-2 text-xs text-fg-muted">{day_label(&app.today.get_value())}</p>
                    </div>
                    <button
                        type="button"
                        class=cn([button_class(Variant::Secondary, Size::Md).as_str(), "size-9 px-0 sm:size-auto sm:h-10 sm:px-4"])
                        aria-label="All apps"
                        on:click=move |_| on_home.run(())
                    >
                        <Lucide icon=Icon::House size=15 />
                        <span class="sr-only sm:not-sr-only">"All apps"</span>
                    </button>
                </div>
                <div class="contents sm:mb-6 sm:flex">
                    <div role="tablist" aria-label="Move sections" class=cn([TABS_LIST, PHONE_TAB_BAR])>
                        {Tab::ALL
                            .into_iter()
                            .map(|tab| {
                                let on = move || app.tab.get() == tab;
                                view! {
                                    <button
                                        type="button"
                                        role="tab"
                                        aria-selected=move || on().to_string()
                                        data-state=move || if on() { "active" } else { "inactive" }
                                        class=cn([TABS_TRIGGER, "shrink-0 justify-center px-3 sm:px-4"])
                                        on:click=move |_| app.tab.set(tab)
                                    >
                                        {tab.label()}
                                    </button>
                                }
                            })
                            .collect_view()}
                    </div>
                </div>
                <div role="tabpanel" class="page-stack mt-0 min-w-0">
                    {move || match app.tab.get() {
                        Tab::Today => today::Today().into_any(),
                        Tab::Gym => gym::Gym().into_any(),
                        Tab::Food => food::FoodPage().into_any(),
                        Tab::Body => body::BodyPage().into_any(),
                        Tab::Plan => plan::Plan().into_any(),
                    }}
                </div>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_labelled_and_shifted() {
        assert_eq!(day_label("2026-12-04"), "Fri 4 Dec");
        assert_eq!(day_label("2026-10-11"), "Sun 11 Oct");
        assert_eq!(day_label("soon"), "soon");
        assert_eq!(shift_day("2026-12-01", -1), "2026-11-30");
        assert_eq!(shift_day("2028-02-28", 1), "2028-02-29");
        assert_eq!(shift_day("2026-12-31", 1), "2027-01-01");
    }

    #[test]
    fn numbers_take_a_comma() {
        assert_eq!(number(" 82,5 "), Ok(Some(82.5)));
        assert_eq!(number(""), Ok(None));
        assert!(number("lots").is_err());
    }
}
