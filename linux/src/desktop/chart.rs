//! Use the question IDs on historical entries, including retired choices.
//! One selector entry per numeric field or category keeps the chart compact.
use super::*;
use gtk::Orientation::Vertical;
use std::collections::{BTreeMap, HashSet};

struct Measure {
    id: String,
    label: String,
    kind: String,
    category: Option<Value>,
}

struct Day {
    date: String,
    value: f64,
    label: String,
}

fn measures(entries: &[Value]) -> Vec<Measure> {
    let mut seen = HashSet::new();
    let mut result = vec![];
    for q in entries
        .iter()
        .flat_map(|n| n["questions"].as_array().into_iter().flatten())
    {
        let (Some(id), Some(kind), Some(label)) =
            (q["id"].as_str(), q["type"].as_str(), q["label"].as_str())
        else {
            continue;
        };
        let mut add = |category: Option<Value>, name: &str| {
            if seen.insert((id, category.clone())) {
                result.push(Measure {
                    id: id.to_owned(),
                    kind: kind.to_owned(),
                    label: if category.is_some() {
                        format!("{label} · {name}")
                    } else {
                        label.to_owned()
                    },
                    category,
                });
            }
        };
        match kind {
            "number" | "time" | "duration" | "scale" => add(None, ""),
            "yes-no" => {
                add(Some(true.into()), "Yes");
                add(Some(false.into()), "No");
            }
            "choice" => {
                for c in q["choices"].as_array().into_iter().flatten() {
                    add(
                        Some(c["id"].clone()),
                        c["label"].as_str().unwrap_or_default(),
                    );
                }
            }
            _ => (),
        }
    }
    result
}

fn days(entries: &[Value], measure: &Measure) -> Vec<Day> {
    let mut grouped = BTreeMap::new();
    for entry in entries {
        let Some(date) = entry["entry-on"].as_str() else {
            continue;
        };
        let answer = &entry["answers"][&measure.id];
        if answer.is_null() {
            continue;
        }
        let value = if let Some(category) = &measure.category {
            f64::from(answer == category)
        } else if measure.kind == "time" {
            let Some((h, m)) = answer.as_str().and_then(|s| s.split_once(':')) else {
                continue;
            };
            let (Ok(h), Ok(m)) = (h.parse::<f64>(), m.parse::<f64>()) else {
                continue;
            };
            h * 60. + m
        } else if let Some(v) = answer.as_f64() {
            v
        } else {
            continue;
        };
        let (sum, count) = grouped.entry(date).or_insert((0., 0.));
        *sum += value;
        *count += 1.;
    }
    let skip = grouped.len().saturating_sub(14);
    grouped
        .into_iter()
        .skip(skip)
        .map(|(date, (sum, count))| {
            let value = if measure.category.is_some() {
                sum
            } else {
                sum / count
            };
            let label = match measure.kind.as_str() {
                "time" => format!("{:02}:{:02}", value as u32 / 60, value as u32 % 60),
                "duration" => format!("{value:.1} min"),
                "choice" | "yes-no" => format!("{value:.0}"),
                _ => format!("{value:.1}"),
            };
            Day {
                date: date.to_owned(),
                value,
                label,
            }
        })
        .collect()
}

fn plot(body: &gtk::Box, measure: &Measure, days: Vec<Day>) {
    while let Some(child) = body.first_child() {
        body.remove(&child);
    }
    if days.is_empty() {
        body.append(&layout::label("No recorded answers yet", "secondary"));
        return;
    }
    let caption = if measure.category.is_some() {
        "Daily count"
    } else {
        "Daily average"
    };
    body.append(&layout::label(
        &format!("{caption}   ·   Last 14 recorded days"),
        "secondary",
    ));
    let grid = gtk::Grid::builder()
        .column_spacing(12)
        .row_spacing(12)
        .build();
    let low = days.iter().map(|d| d.value).fold(0., f64::min);
    let high = days.iter().map(|d| d.value).fold(0., f64::max);
    let scale = if high > low { high - low } else { 1. };
    for (index, day) in days.into_iter().enumerate() {
        let row = index as i32;
        let bar = gtk::DrawingArea::builder()
            .height_request(18)
            .hexpand(true)
            .css_classes(["accent"])
            .build();
        bar.set_draw_func(move |bar, cr, w, h| {
            let c = bar.color();
            let (r, g, b) = (
                f64::from(c.red()),
                f64::from(c.green()),
                f64::from(c.blue()),
            );
            let (w, h) = (f64::from(w), f64::from(h));
            let zero = -low / scale * w;
            cr.set_source_rgba(r, g, b, 0.08);
            cr.rectangle(0., 3., w, h - 6.);
            let _ = cr.fill();
            cr.set_source_rgba(r, g, b, 0.95);
            cr.rectangle(zero, 3., day.value / scale * w, h - 6.);
            if low < 0. {
                cr.rectangle(zero, 0., 1., h);
            }
            let _ = cr.fill();
        });
        grid.attach(&layout::label(&day.date, "body"), 0, row, 1, 1);
        grid.attach(&bar, 1, row, 1, 1);
        let label = layout::label(&day.label, "heading");
        label.set_xalign(1.);
        grid.attach(&label, 2, row, 1, 1);
    }
    body.append(&grid);
}

pub(super) fn show(ui: &Rc<Workspace>, journal: &Value) {
    let mut request = json!({"op":"list","journal":journal["id"]});
    if ui.layout.view() == "timeline" {
        super::journal::entry_dates(&ui.layout, &mut request);
    }
    let Some(mut data) = ui.request(request) else {
        return;
    };
    let Value::Array(entries) = data["notes"].take() else {
        return;
    };
    let options = measures(&entries);
    if options.is_empty() {
        ui.toast("Add entries with measurements or choices to chart this journal");
        return;
    }
    let panel = gtk::Box::new(Vertical, 18);
    layout::inset(&panel, 18, 16);
    let labels = options.iter().map(|m| m.label.as_str()).collect::<Vec<_>>();
    let select = forms::choices(&forms::group(&panel), "Question", &labels, 0);
    let body = gtk::Box::new(Vertical, 16);
    panel.append(&body);
    let render = move |row: &adw::ComboRow| {
        if let Some(measure) = options.get(row.selected() as usize) {
            plot(&body, measure, days(&entries, measure));
        }
    };
    render(&select);
    select.connect_selected_notify(render);
    weekly::dialog(ui, "Daily chart", &layout::scroll(&panel), 500, 570);
}

pub(super) fn render_inline(host: &gtk::Box, entries: &[Value]) {
    use gtk::Orientation::Horizontal;

    let previous = host
        .first_child()
        .and_then(|widget| widget.downcast::<gtk::Box>().ok())
        .and_then(|panel| panel.first_child())
        .and_then(|widget| widget.first_child())
        .and_then(|widget| widget.downcast::<gtk::DropDown>().ok())
        .and_then(|picker| picker.selected_item()?.downcast::<gtk::StringObject>().ok())
        .map(|item| item.string());
    while let Some(child) = host.first_child() {
        host.remove(&child);
    }
    let panel = gtk::Box::new(Vertical, 10);
    panel.add_css_class("classic-chart");
    host.append(&panel);
    let options = measures(entries);
    if options.is_empty() {
        panel.append(&layout::label(
            "No measurements in this date range",
            "secondary",
        ));
        return;
    }
    let labels = options
        .iter()
        .map(|measure| measure.label.as_str())
        .collect::<Vec<_>>();
    let picker = gtk::DropDown::from_strings(&labels);
    picker.update_property(&[gtk::accessible::Property::Label("Measurement")]);
    if let Some(index) = previous
        .as_ref()
        .and_then(|label| labels.iter().position(|name| label == *name))
    {
        picker.set_selected(index as u32);
    }
    let header = gtk::Box::new(Horizontal, 8);
    header.append(&picker);
    panel.append(&header);
    let bars = gtk::Box::new(Horizontal, 4);
    panel.append(&bars);
    let entries = entries.to_owned();
    let render = move |picker: &gtk::DropDown| {
        while let Some(child) = bars.first_child() {
            bars.remove(&child);
        }
        let points = days(&entries, &options[picker.selected() as usize]);
        if points.is_empty() {
            bars.append(&layout::label("No recorded answers", "secondary"));
            return;
        }
        let low = points.iter().map(|point| point.value).fold(0., f64::min);
        let high = points.iter().map(|point| point.value).fold(0., f64::max);
        let span = (high - low).max(f64::EPSILON);
        let count = points.len();
        for (index, point) in points.into_iter().enumerate() {
            let col = gtk::Box::new(Vertical, 4);
            col.set_hexpand(true);
            col.set_tooltip_text(Some(&format!("{} · {}", point.date, point.label)));
            let value = layout::label(&point.label, "secondary");
            value.set_xalign(0.5);
            col.append(&value);
            let bar = gtk::DrawingArea::builder()
                .height_request(66)
                .css_classes(["accent"])
                .build();
            bar.set_draw_func(move |area, cr, width, height| {
                let color = area.color();
                let width = f64::from(width);
                let available = f64::from(height) - 2.;
                let zero = high / span * available + 1.;
                let size = point.value / span * available;
                let bar_width = (width * 0.54).min(42.);
                cr.set_source_rgba(
                    color.red().into(),
                    color.green().into(),
                    color.blue().into(),
                    0.85,
                );
                cr.rectangle((width - bar_width) / 2., zero - size, bar_width, size);
                let _ = cr.fill();
                cr.set_source_rgba(
                    color.red().into(),
                    color.green().into(),
                    color.blue().into(),
                    0.22,
                );
                cr.rectangle(0., zero, width, 1.);
                let _ = cr.fill();
            });
            col.append(&bar);
            let date = if count <= 7 || index % 2 == 0 {
                chrono::NaiveDate::parse_from_str(&point.date, "%Y-%m-%d")
                    .map(|date| date.format("%b %-d").to_string())
                    .unwrap_or(point.date)
            } else {
                String::new()
            };
            let label = layout::label(&date, "secondary");
            label.set_width_chars(1);
            label.set_xalign(0.5);
            col.append(&label);
            bars.append(&col);
        }
    };
    render(&picker);
    picker.connect_selected_notify(render);
}

#[test]
fn daily_values_preserve_categories_and_missing_days() {
    let fields = json!([{"id":"n","type":"number","label":"Temperature"},{"id":"y","type":"yes-no","label":"Rain"}]);
    let entries = vec![
        json!({"entry-on":"2026-01-01","questions":fields,"answers":{"n":-3,"y":false}}),
        json!({"entry-on":"2026-01-01","questions":fields,"answers":{"n":1}}),
        json!({"entry-on":"2026-01-02","questions":fields,"answers":{"y":true}}),
    ];
    let series = measures(&entries);
    let numeric = days(&entries, &series[0]);
    assert_eq!(numeric.len(), 1);
    assert_eq!(numeric[0].value, -1.);
    let yes = days(&entries, &series[1]);
    assert_eq!((yes[0].value, yes[1].value), (0., 1.));
}
