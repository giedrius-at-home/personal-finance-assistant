//! Move → Body: weight and tape measurements, progress pictures, and the
//! gym's body composition scans (read from a picture of the sheet, then
//! checked by the owner before anything is saved).

use std::collections::BTreeMap;
use std::sync::Arc;

use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use move_types::{Body, Measurement, Photo, Picture, SCAN_FIELDS, Scan, number};
use serde_json::json;

use super::today::Unavailable;
use super::{Refusal, day_label, js, send, state};
use crate::api::{invoke, load};
use crate::ds::charts::{Line, LineChart, Series};
use crate::ds::patterns::{ACTIONS, FIELD_ROW, HINT, MUTED, SECTION_GRID};
use crate::ds::{
    Button, CONTROL, Card, CardDescription, CardHeader, CardTitle, Field, Heading, Icon, Input,
    Lucide, Select, Size, Skeleton, TABLE, TABLE_CONTAINER, TCELL, TCELL_NUM, TH, TH_NUM, TROW,
    Variant,
};

/// Progress pictures are sent no larger than this a side; scan sheets get
/// more, so the small print stays readable.
const PHOTO_PIXELS: u32 = 1600;
const SHEET_PIXELS: u32 = 2400;

/// The picture chosen in `input`, shrunk; `None` when nothing was chosen.
async fn picked(
    input: Option<web_sys::HtmlInputElement>,
    pixels: u32,
) -> Result<Option<Picture>, String> {
    let Some(input) = input else { return Ok(None) };
    let found = js::picked_picture(&input, pixels)
        .await
        .map_err(|e| js::reason(&e))?;
    let text = found.as_string().unwrap_or_default();
    if text.is_empty() {
        return Ok(None);
    }
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| e.to_string())
}

// ---- measurements -------------------------------------------------------

#[component]
fn Measure(kinds: Signal<Vec<(String, String)>>) -> impl IntoView {
    let app = state();
    let date = RwSignal::new(app.today.get_value());
    // One text per kind, kept while the list reloads.
    let typed = StoredValue::new(BTreeMap::<String, RwSignal<String>>::new());
    let field = move |kind: &str| {
        if let Some(found) = typed.with_value(|t| t.get(kind).copied()) {
            return found;
        }
        let made = RwSignal::new(String::new());
        typed.update_value(|t| {
            t.insert(kind.to_owned(), made);
        });
        made
    };
    let (own, own_unit, own_value) = (
        RwSignal::new(String::new()),
        RwSignal::new("cm".to_owned()),
        RwSignal::new(String::new()),
    );
    let error = RwSignal::new(None::<String>);
    let save = move |_| {
        let mut values = Vec::new();
        for (kind, unit) in kinds.get_untracked() {
            match super::number(&field(&kind).get_untracked()) {
                Ok(Some(value)) => values.push((kind, unit, value)),
                Ok(None) => {}
                Err(why) => return error.set(Some(why)),
            }
        }
        match super::number(&own_value.get_untracked()) {
            Ok(Some(value)) => values.push((own.get_untracked(), own_unit.get_untracked(), value)),
            Ok(None) => {}
            Err(why) => return error.set(Some(why)),
        }
        let draft = json!({ "draft": { "date": date.get_untracked(), "values": values } });
        send::<()>("move_save_measurements", draft, error, move |()| {
            typed.with_value(|t| t.values().for_each(|s| s.set(String::new())));
            own.set(String::new());
            own_value.set(String::new());
        });
    };
    view! {
        <Card>
            <CardHeader>
                <div>
                    <CardTitle level=Heading::H2>"Measure"</CardTitle>
                    <CardDescription>"Fill in what you measured; the rest stays as it was."</CardDescription>
                </div>
                <Input value=date kind="date" label="Day" class="w-40" />
            </CardHeader>
            <div class="grid gap-4">
                <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
                    {move || kinds.get().into_iter().map(|(kind, unit)| {
                        let id = format!("measure-{}", kind.to_lowercase().replace(' ', "-"));
                        view! {
                            <Field label=format!("{kind} ({unit})") id=id.clone()>
                                <Input value=field(&kind) id=id kind="number" step="0.1" min="0" />
                            </Field>
                        }
                    }).collect_view()}
                </div>
                <div class=FIELD_ROW>
                    <Field label="Something else" id="measure-own" class="min-w-0 flex-1 basis-40">
                        <Input value=own id="measure-own" placeholder="Calf" />
                    </Field>
                    <Field label="Unit" id="measure-own-unit" class="basis-20">
                        <Input value=own_unit id="measure-own-unit" />
                    </Field>
                    <Field label="Value" id="measure-own-value" class="basis-24">
                        <Input value=own_value id="measure-own-value" kind="number" step="0.1" min="0" />
                    </Field>
                    <Button on_click=Callback::new(save)>"Save measurements"</Button>
                </div>
                <Refusal error />
            </div>
        </Card>
    }
}

/// The newest value of each kind with its change since the one before.
fn latest(measurements: &[Measurement]) -> Vec<(Measurement, Option<Measurement>)> {
    let mut out: Vec<(Measurement, Option<Measurement>)> = Vec::new();
    // Newest first.
    for m in measurements {
        match out
            .iter_mut()
            .find(|(l, _)| l.kind.eq_ignore_ascii_case(&m.kind))
        {
            Some((_, before)) if before.is_none() => *before = Some(m.clone()),
            Some(_) => {}
            None => out.push((m.clone(), None)),
        }
    }
    out
}

fn trends(body: &Body) -> impl IntoView + use<> {
    let rows = latest(&body.measurements);
    if rows.is_empty() {
        return view! { <p class=MUTED>"Nothing measured yet."</p> }.into_any();
    }
    let error = RwSignal::new(None::<String>);
    let mut weights: Vec<&Measurement> = body
        .measurements
        .iter()
        .filter(|m| m.kind.eq_ignore_ascii_case("weight"))
        .collect();
    weights.reverse();
    let chart = (weights.len() > 1).then(|| {
        let categories = weights
            .iter()
            .map(|m| day_label(&m.date))
            .collect::<Vec<_>>();
        let every = (categories.len() / 6).max(1);
        let values = weights.iter().map(|m| Some(m.value)).collect();
        view! {
            <LineChart
                categories
                series=vec![Series::new(0, "weight", "Weight", values).line(Line::Straight)]
                format=Arc::new(|v: f64| format!("{} kg", number(v)))
                height=200
                label_every=every
                label="Weight".to_owned()
            />
        }
    });
    view! {
        {chart}
        <div class=TABLE_CONTAINER>
            <table class=TABLE>
                <thead><tr>
                    <th class=TH>"Measurement"</th>
                    <th class=TH_NUM>"Latest"</th>
                    <th class=TH_NUM>"Change"</th>
                    <th class=TH>"Measured"</th>
                    <th class=TH></th>
                </tr></thead>
                <tbody>
                    {rows.into_iter().map(|(now, before)| {
                        let change = before.map(|b| {
                            let by = now.value - b.value;
                            format!("{}{} since {}", if by > 0.0 { "+" } else { "" }, number(by), day_label(&b.date))
                        });
                        let id = now.id.clone();
                        view! {
                            <tr class=TROW>
                                <td class=TCELL>{now.kind.clone()}</td>
                                <td class=TCELL_NUM>{format!("{} {}", number(now.value), now.unit)}</td>
                                <td class=TCELL_NUM>{change.unwrap_or_else(|| "–".into())}</td>
                                <td class=TCELL>
                                    {day_label(&now.date)}
                                    {(now.source != "manual").then(|| format!(" · {}", now.source))}
                                </td>
                                <td class=TCELL>
                                    <Button variant=Variant::Ghost size=Size::IconSm label=format!("Remove the latest {}", now.kind)
                                        on_click=Callback::new(move |_| send::<()>("move_delete_measurement", json!({ "id": id.clone() }), error, |()| {}))>
                                        <Lucide icon=Icon::Trash2 size=14 />
                                    </Button>
                                </td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
        </div>
        <Refusal error />
    }
    .into_any()
}

// ---- pictures -----------------------------------------------------------

/// One stored picture, fetched when it is shown.
#[component]
fn Thumb(photo: Photo) -> impl IntoView {
    let id = photo.id.clone();
    let picture = load::<Picture, _>("move_photo", move || json!({ "id": id.clone() }));
    let error = RwSignal::new(None::<String>);
    let (id, alt) = (
        photo.id.clone(),
        format!("{} on {}", photo.pose, day_label(&photo.date)),
    );
    view! {
        <figure class="m-0 grid gap-1">
            {move || match picture.data.get() {
                Some(Ok(p)) => view! {
                    <img class="aspect-[3/4] w-full rounded-lg object-cover" alt=alt.clone() src=format!("data:{};base64,{}", p.mime, p.data) />
                }.into_any(),
                Some(Err(_)) => view! {
                    <div class="flex aspect-[3/4] w-full items-center justify-center rounded-lg bg-soft text-fg-muted"><Lucide icon=Icon::ImageOff size=18 /></div>
                }.into_any(),
                None => view! { <Skeleton class="aspect-[3/4] w-full rounded-lg" /> }.into_any(),
            }}
            <figcaption class="flex items-center justify-between gap-2 text-xs text-fg-muted">
                <span>{format!("{} · {}", photo.pose, day_label(&photo.date))}</span>
                <Button variant=Variant::Ghost size=Size::IconSm label="Remove this picture"
                    on_click=Callback::new(move |_| send::<()>("move_delete_photo", json!({ "id": id.clone() }), error, |()| {}))>
                    <Lucide icon=Icon::Trash2 size=13 />
                </Button>
            </figcaption>
            <Refusal error />
        </figure>
    }
}

#[component]
fn Pictures(photos: Signal<Vec<Photo>>) -> impl IntoView {
    let app = state();
    let date = RwSignal::new(app.today.get_value());
    let pose = RwSignal::new("Front".to_owned());
    let input = NodeRef::<html::Input>::new();
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let all = RwSignal::new(false);
    let poses = Signal::derive(|| {
        ["Front", "Side", "Back"]
            .iter()
            .map(|p| ((*p).to_owned(), (*p).to_owned()))
            .collect::<Vec<_>>()
    });
    let add = move |_| {
        busy.set(true);
        spawn_local(async move {
            match picked(input.get_untracked(), PHOTO_PIXELS).await {
                Ok(Some(picture)) => {
                    let args = json!({ "date": date.get_untracked(), "pose": pose.get_untracked(), "picture": picture });
                    send::<Photo>("move_add_photo", args, error, move |_| {
                        if let Some(input) = input.get_untracked() {
                            js::clear_input(&input);
                        }
                    });
                }
                Ok(None) => error.set(Some("Choose a picture first.".into())),
                Err(why) => error.set(Some(why)),
            }
            busy.set(false);
        });
    };
    view! {
        <Card>
            <CardHeader>
                <div>
                    <CardTitle level=Heading::H2>"Progress pictures"</CardTitle>
                    <CardDescription>"Kept on your server only; never sent anywhere else."</CardDescription>
                </div>
            </CardHeader>
            <div class="grid gap-4">
                <div class=FIELD_ROW>
                    <Field label="Picture" id="photo-file" class="min-w-0 flex-[2] basis-56">
                        <input node_ref=input id="photo-file" type="file" accept="image/*" class=cn_file() />
                    </Field>
                    <Field label="Pose" id="photo-pose" class="basis-28 flex-1">
                        <Select value=pose options=poses id="photo-pose" />
                    </Field>
                    <Field label="Day" id="photo-date" class="basis-40">
                        <Input value=date id="photo-date" kind="date" />
                    </Field>
                    <Button on_click=Callback::new(add) disabled=Signal::derive(move || busy.get())>
                        {move || if busy.get() { "Adding…" } else { "Add picture" }}
                    </Button>
                </div>
                <Refusal error />
                {move || {
                    let list = photos.get();
                    if list.is_empty() {
                        return view! { <p class=MUTED>"No pictures yet."</p> }.into_any();
                    }
                    let more = list.len() > 8 && !all.get();
                    let shown: Vec<Photo> = if more { list.into_iter().take(8).collect() } else { list };
                    view! {
                        <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
                            <For each=move || shown.clone() key=|p| p.id.clone() children=|photo| view! { <Thumb photo /> } />
                        </div>
                        {more.then(|| view! {
                            <div><Button variant=Variant::Secondary size=Size::Sm on_click=Callback::new(move |_| all.set(true))>"Show all pictures"</Button></div>
                        })}
                    }.into_any()
                }}
            </div>
        </Card>
    }
}

fn cn_file() -> String {
    format!(
        "{CONTROL} h-auto py-2 file:mr-3 file:rounded-pill file:border-0 file:bg-soft file:px-3 file:py-1 file:text-xs file:font-medium file:text-fg"
    )
}

// ---- scans --------------------------------------------------------------

#[derive(Clone, Copy)]
struct ScanForm {
    open: RwSignal<bool>,
    date: RwSignal<String>,
    device: RwSignal<String>,
    values: StoredValue<Vec<(&'static str, RwSignal<String>)>>,
    /// The sheet's picture, kept with the scan when it was read from one.
    sheet: StoredValue<Option<Picture>>,
    error: RwSignal<Option<String>>,
}

impl ScanForm {
    fn new() -> Self {
        Self {
            open: RwSignal::new(false),
            date: RwSignal::new(String::new()),
            device: RwSignal::new(String::new()),
            values: StoredValue::new(
                SCAN_FIELDS
                    .iter()
                    .map(|(key, _, _)| (*key, RwSignal::new(String::new())))
                    .collect(),
            ),
            sheet: StoredValue::new(None),
            error: RwSignal::new(None),
        }
    }

    fn show(&self, scan: &Scan, sheet: Option<Picture>) {
        self.date.set(scan.date.clone());
        self.device.set(scan.device.clone());
        self.values.with_value(|values| {
            for (key, text) in values {
                text.set(
                    scan.values
                        .get(*key)
                        .map(|v| number(*v))
                        .unwrap_or_default(),
                );
            }
        });
        self.sheet.set_value(sheet);
        self.error.set(None);
        self.open.set(true);
    }

    fn scan(&self) -> Result<Scan, String> {
        let mut values = BTreeMap::new();
        for (key, text) in self.values.get_value() {
            if let Some(value) = super::number(&text.get_untracked())? {
                values.insert(key.to_owned(), value);
            }
        }
        Ok(Scan {
            id: String::new(),
            date: self.date.get_untracked(),
            device: self.device.get_untracked(),
            values,
            photo_id: None,
        })
    }
}

#[component]
fn Scans(scans: Signal<Vec<Scan>>) -> impl IntoView {
    let app = state();
    let form = ScanForm::new();
    let input = NodeRef::<html::Input>::new();
    let reading = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let read = move |_| {
        reading.set(true);
        error.set(None);
        spawn_local(async move {
            let outcome = match picked(input.get_untracked(), SHEET_PIXELS).await {
                Ok(Some(picture)) => {
                    invoke::<Scan>("move_read_scan", &json!({ "picture": picture }))
                        .await
                        .map(|scan| (scan, picture))
                }
                Ok(None) => Err("Choose a picture of the scan sheet first.".to_owned()),
                Err(why) => Err(why),
            };
            match outcome {
                Ok((scan, picture)) => form.show(&scan, Some(picture)),
                Err(why) => error.set(Some(why)),
            }
            reading.set(false);
        });
    };
    let by_hand = move |_| {
        form.show(
            &Scan {
                date: app.today.get_value(),
                ..Scan::default()
            },
            None,
        );
    };
    let save = move |_| match form.scan() {
        Ok(scan) => {
            let args = json!({ "scan": scan, "sheet": form.sheet.get_value() });
            send::<Scan>("move_save_scan", args, form.error, move |_| {
                form.open.set(false);
                if let Some(input) = input.get_untracked() {
                    js::clear_input(&input);
                }
            });
        }
        Err(why) => form.error.set(Some(why)),
    };
    let list_error = RwSignal::new(None::<String>);
    view! {
        <Card>
            <CardHeader>
                <div>
                    <CardTitle level=Heading::H2>"Body scans"</CardTitle>
                    <CardDescription>"Take a picture of the gym's scan sheet (InBody and the like). Mistral reads the figures; you check them before they are saved."</CardDescription>
                </div>
            </CardHeader>
            <div class="grid gap-4">
                <div class=FIELD_ROW>
                    <Field label="Scan sheet" id="scan-file" class="min-w-0 flex-1 basis-56">
                        <input node_ref=input id="scan-file" type="file" accept="image/*" class=cn_file() />
                    </Field>
                    <Button on_click=Callback::new(read) disabled=Signal::derive(move || reading.get())>
                        {move || if reading.get() { "Reading the sheet…" } else { "Read the sheet" }}
                    </Button>
                    <Button variant=Variant::Secondary on_click=Callback::new(by_hand)>"Enter by hand"</Button>
                </div>
                <Refusal error />
                {move || form.open.get().then(|| view! {
                    <div class="grid gap-4 rounded-lg bg-card-muted p-4 sm:p-5">
                        <p class="text-sm font-semibold">"Check the figures against the sheet"</p>
                        <div class=FIELD_ROW>
                            <Field label="Test date" id="scan-date" class="basis-40">
                                <Input value=form.date id="scan-date" kind="date" />
                            </Field>
                            <Field label="Device" id="scan-device" class="min-w-0 flex-1 basis-40">
                                <Input value=form.device id="scan-device" placeholder="InBody580" />
                            </Field>
                        </div>
                        <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
                            {form.values.get_value().into_iter().zip(SCAN_FIELDS).map(|((key, text), (_, label, unit))| {
                                let id = format!("scan-{key}");
                                let label = if unit.is_empty() { label.to_owned() } else { format!("{label} ({unit})") };
                                view! {
                                    <Field label id=id.clone()>
                                        <Input value=text id=id kind="number" step="any" min="0" />
                                    </Field>
                                }
                            }).collect_view()}
                        </div>
                        <div class=ACTIONS>
                            <Button on_click=Callback::new(save)>"Save the scan"</Button>
                            <Button variant=Variant::Ghost on_click=Callback::new(move |_| form.open.set(false))>"Discard"</Button>
                            <span class=HINT>"Weight and body fat also go to that day's measurements."</span>
                        </div>
                        <Refusal error=form.error />
                    </div>
                })}
                {move || {
                    let list = scans.get();
                    if list.is_empty() {
                        return view! { <p class=MUTED>"No scans yet."</p> }.into_any();
                    }
                    let shown = &SCAN_FIELDS[..7];
                    view! {
                        <div class=TABLE_CONTAINER>
                            <table class=cn_scan_table()>
                                <thead><tr>
                                    <th class=TH>"Scan"</th>
                                    {shown.iter().map(|(_, label, unit)| view! {
                                        <th class=TH_NUM>{if unit.is_empty() { (*label).to_owned() } else { format!("{label} {unit}") }}</th>
                                    }).collect_view()}
                                    <th class=TH></th>
                                </tr></thead>
                                <tbody>
                                    {list.into_iter().map(|scan| {
                                        let id = scan.id.clone();
                                        let rest: Vec<String> = SCAN_FIELDS[7..]
                                            .iter()
                                            .filter_map(|(key, label, unit)| {
                                                scan.values.get(*key).map(|v| format!("{label}: {} {unit}", number(*v)))
                                            })
                                            .collect();
                                        view! {
                                            <tr class=TROW title=rest.join("\n")>
                                                <td class=TCELL>
                                                    {day_label(&scan.date)}
                                                    <span class="block text-xs text-fg-muted">{scan.date.get(..4).unwrap_or_default().to_owned()}" "{scan.device.clone()}</span>
                                                </td>
                                                {shown.iter().map(|(key, _, _)| view! {
                                                    <td class=TCELL_NUM>{scan.values.get(*key).map(|v| number(*v)).unwrap_or_else(|| "–".into())}</td>
                                                }).collect_view()}
                                                <td class=TCELL>
                                                    <Button variant=Variant::Ghost size=Size::IconSm label=format!("Remove the scan of {}", scan.date)
                                                        on_click=Callback::new(move |_| send::<()>("move_delete_scan", json!({ "id": id.clone() }), list_error, |()| {}))>
                                                        <Lucide icon=Icon::Trash2 size=14 />
                                                    </Button>
                                                </td>
                                            </tr>
                                        }
                                    }).collect_view()}
                                </tbody>
                            </table>
                        </div>
                    }.into_any()
                }}
                <Refusal error=list_error />
            </div>
        </Card>
    }
}

fn cn_scan_table() -> String {
    format!("{TABLE} min-w-[40rem]")
}

#[component]
pub fn BodyPage() -> impl IntoView {
    let app = state();
    let body = load::<Body, _>("move_body", move || {
        app.revision.track();
        json!({})
    });
    let part = move || body.data.get().and_then(Result::ok);
    let kinds = Signal::derive(move || part().map(|b| b.kinds).unwrap_or_default());
    let photos = Signal::derive(move || part().map(|b| b.photos).unwrap_or_default());
    let scans = Signal::derive(move || part().map(|b| b.scans).unwrap_or_default());
    view! {
        <div class=SECTION_GRID>
            {move || match body.data.get() {
                Some(Err(why)) => view! { <Unavailable why /> }.into_any(),
                None => view! { <Skeleton class="h-56 rounded-xl" /> }.into_any(),
                Some(Ok(_)) => ().into_any(),
            }}
            <Measure kinds />
            <Card>
                <CardHeader>
                    <CardTitle level=Heading::H2>"Where you are"</CardTitle>
                </CardHeader>
                {move || part().map(|b| trends(&b))}
            </Card>
            <Scans scans />
            <Pictures photos />
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(date: &str, kind: &str, value: f64) -> Measurement {
        Measurement {
            date: date.into(),
            kind: kind.into(),
            value,
            ..Measurement::default()
        }
    }

    #[test]
    fn latest_pairs_each_kind_with_the_one_before() {
        // Newest first, as the server sends them.
        let all = [
            m("2026-12-01", "Weight", 103.0),
            m("2026-12-01", "Waist", 97.0),
            m("2026-11-01", "weight", 104.5),
            m("2026-10-01", "Weight", 105.2),
        ];
        let rows = latest(&all);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0.value, 103.0);
        assert_eq!(rows[0].1.as_ref().map(|b| b.value), Some(104.5));
        assert!(rows[1].1.is_none());
    }
}
