use super::io::DataFile;
use gpui_kit::{
	base::{h_flex, v_flex},
	component::{
		ActiveTheme,
		calendar::{Calendar, CalendarEvent, CalendarState, Date, Matcher},
		chart::{AreaChart, CandlestickChart},
		input::{Input, InputEvent, InputState},
		time_field::{TimeField, TimeFieldEvent, TimeFieldState, TimePrecision},
	},
	*,
};
use jiff::civil::{Date as CivilDate, Time};

const RATIO: f32 = 8.;
const LARGE: Pixels = px(RATIO * 3.);
const MIDDLE: Pixels = px(RATIO * 2.);
const SMALL: Pixels = px(RATIO);

macro_rules! clamp_length {
	($dates:expr, $length:expr, $offset:expr) => {
		$length.clamp(1, $dates.len().saturating_sub($offset).max(1))
	};
}

macro_rules! set_input {
	($this:expr, $input:ident, $setter:ident, $val:expr, $window:expr, $cx:expr) => {
		$this.$input.update($cx, |s, cx| s.$setter($val, $window, cx))
	};
}

macro_rules! day_mut {
	($this:expr) => {
		$this.data.dates.entry($this.date.to_string()).or_default()
	};
}

macro_rules! persist {
	($this:expr, $cx:expr) => {{
		$this.data.save();
		$cx.notify()
	}};
}

macro_rules! time_subscription {
	($cx:expr, $window:expr, $input:expr, $field:ident) => {
		$cx.subscribe_in($input, $window, |this, _, event, _, cx| {
			let TimeFieldEvent::Change(time) = event;
			day_mut!(this).$field = (time.hour() as i32 * 60 + time.minute() as i32) as f64;
			persist!(this, cx);
		})
	};
}

macro_rules! filtered_input {
	($this:expr, $state:expr, $event:expr, $input:ident, $allow_space:expr, $window:expr, $cx:expr) => {{
		if !matches!($event, InputEvent::Change) { return; }
		let value = $state.read($cx).value().to_string();
		let filtered = Self::filter_numeric_input(&value, $allow_space);
		if filtered != value { set_input!($this, $input, set_value, filtered.clone(), $window, $cx); }
		filtered
	}};
}

macro_rules! to_time {
	($value:expr) => {{
		let value = ($value as i64).rem_euclid(1440) as u32;
		Time::new((value / 60) as i8, (value % 60) as i8, 0, 0).unwrap()
	}};
}

macro_rules! field {
	($cx:ident, $child:expr) => {
		h_flex().w(relative(0.8)).p(SMALL).shadow_md().rounded(SMALL).justify_center().child($child).bg($cx.theme().background)
	};
}

macro_rules! input {
	($cx:ident, $state:expr) => {
		field!($cx, Input::new($state).appearance(false).w_full().text_center().text_color($cx.theme().foreground))
	};
}

macro_rules! time_input {
	($cx:ident, $state:expr) => {
		field!($cx, TimeField::new($state).border_0())
	};
}

macro_rules! data_input {
	($label:expr, $average:expr, $input:expr) => {
		v_flex().w_full().items_center().gap_2().child(div().w_full().text_center().child(format!("{} {}", $label, $average))).child($input)
	};
}

macro_rules! head {
	($text:expr) => {
		div().w_full().p(MIDDLE).text_center().text_size(LARGE).font_weight(FontWeight::BOLD).child($text)
	};
}

macro_rules! chart {
	($cx:ident, $chart:expr) => {
		v_flex().w_full().flex_1().min_h_0().child(div().w_full().flex_1().min_h_0().child($chart.x_axis(false).grid(false))).bg($cx.theme().background)
	};
}

macro_rules! area {
	($cx:ident, $data:expr, $name:expr, $y:expr) => {
		AreaChart::new($data).name($name).stroke($cx.theme().chart_1).fill($cx.theme().chart_1).x(|d| d.0.clone()).y($y)
	};
}

pub struct App {
	data: DataFile,
	date: CivilDate,
	offset: usize,

	calendar: Entity<CalendarState>,
	weight_input: Entity<InputState>,
	sleep_input: Entity<TimeFieldState>,
	awake_input: Entity<TimeFieldState>,
	spend_input: Entity<InputState>,
	length_input: Entity<InputState>,
	offset_input: Entity<InputState>,

	_subscriptions: Vec<Subscription>,
}

impl App {
	fn today() -> CivilDate {
		jiff::ZonedDateTime::now().date()
	}

	fn offset_for_date(data: &DataFile, date: CivilDate) -> usize {
		let key = date.to_string();
		data.dates.keys().position(|k| k == &key).map(|i| data.dates.len() - i - 1).unwrap_or(0)
	}

	fn num_to_time(value: f64) -> String {
		let m = (value as i64).rem_euclid(1440);
		format!("{:02}:{:02}", m / 60, m % 60)
	}

	fn check_sleep(sleep: f64) -> f64 {
		if sleep < 720. { sleep } else { sleep - 1440. }
	}

	fn avg(values: impl Iterator<Item = f64>) -> f64 {
		let (sum, count) = values.fold((0., 0), |(s, c), v| (s + v, c + 1));
		if count == 0 { 0. } else { sum / count as f64 }
	}

	fn sync_inputs(&self, window: &mut Window, cx: &mut Context<Self>) {
		let day = &self.data.dates[&self.date.to_string()];
		set_input!(self, weight_input, set_value, day.weight.to_string(), window, cx);
		set_input!(self, sleep_input, set_time, to_time!(day.sleep), window, cx);
		set_input!(self, awake_input, set_time, to_time!(day.awake), window, cx);
		set_input!(self, spend_input, set_value, day.spend.iter().map(ToString::to_string).collect::<Vec<_>>().join(" "), window, cx);
		set_input!(self, length_input, set_value, self.data.configs.length.to_string(), window, cx);
		set_input!(self, offset_input, set_value, self.offset.to_string(), window, cx);
	}

	fn filter_numeric_input(value: &str, allow_space: bool) -> String {
		let mut has_dot = false;
		value
			.chars()
			.filter(|&c| {
				if c.is_ascii_digit() {
					true
				} else if allow_space && c == ' ' {
					has_dot = false;
					true
				} else if c == '.' && !has_dot {
					has_dot = true;
					true
				} else {
					false
				}
			})
			.collect()
	}

	pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
		let mut data = DataFile::load();
		let date = Self::today();
		data.dates.entry(date.to_string()).or_default();
		let offset = Self::offset_for_date(&data, date);
		data.configs.length = clamp_length!(data.dates, data.configs.length, offset);

		let calendar = cx.new(|cx| {
			let today = jiff::ZonedDateTime::now().date();
			let min_date = data.dates.keys().next().and_then(|d| d.parse::<CivilDate>().ok()).unwrap_or(today);
			let max_date = today;
			let mut calendar = CalendarState::new(window, cx).disabled_matcher(Matcher::custom(move |date| *date < min_date || *date > max_date)).year_range((min_date.year() as i32, max_date.year() as i32 + 1));
			calendar.set_date(date, window, cx);
			calendar
		});

		let weight_input = cx.new(|cx| InputState::new(window, cx).placeholder("WEIGHT"));
		cx.defer_in(window, |this, window, cx| {
			cx.focus_view(&this.weight_input, window);
			this.weight_input.update(cx, |state, cx| {
				state.select_all(window, cx);
			});
		});
		let sleep_input = cx.new(|cx| TimeFieldState::new(window, cx).precision(TimePrecision::Minute));
		let awake_input = cx.new(|cx| TimeFieldState::new(window, cx).precision(TimePrecision::Minute));
		let spend_input = cx.new(|cx| InputState::new(window, cx).placeholder("SPEND"));
		let length_input = cx.new(|cx| InputState::new(window, cx).placeholder("LENGTH").default_value(&data.configs.length.to_string()));
		let offset_input = cx.new(|cx| InputState::new(window, cx).placeholder("OFFSET").default_value(&offset.to_string()));
		length_input.update(cx, |state, cx| {
			state.focus_handle(cx).tab_stop(false);
		});
		offset_input.update(cx, |state, cx| {
			state.focus_handle(cx).tab_stop(false);
		});

		let app = Self {
			_subscriptions: vec![
				cx.subscribe_in(&calendar, window, |this, _, event, window, cx| {
					if let CalendarEvent::Selected(Date::Single(Some(date))) = event {
						let date = *date;
						if date < jiff::civil::date(1970, 1, 1) || date > Self::today() {
							return;
						}

						day_mut!(this);
						this.date = date;
						this.offset = Self::offset_for_date(&this.data, this.date);
						this.data.configs.length = clamp_length!(this.data.dates, this.data.configs.length, this.offset);

						this.sync_inputs(window, cx);
						persist!(this, cx);
					}
				}),
				cx.subscribe_in(&weight_input, window, |this, state, event, window, cx| {
					let filtered = filtered_input!(this, state, event, weight_input, false, window, cx);
					if filtered.is_empty() {
						day_mut!(this).weight = 0.;
					} else {
						let Ok(w) = filtered.parse::<f64>() else {
							return;
						};
						if !(0.0..1000.0).contains(&w) {
							return;
						}
						day_mut!(this).weight = w;
					}
					persist!(this, cx);
				}),
				time_subscription!(cx, window, &sleep_input, sleep),
				time_subscription!(cx, window, &awake_input, awake),
				cx.subscribe_in(&spend_input, window, |this, state, event, window, cx| {
					let filtered = filtered_input!(this, state, event, spend_input, true, window, cx);
					if filtered.ends_with('.') {
						return;
					}
					day_mut!(this).spend = filtered.split_whitespace().filter_map(|s| s.parse::<f64>().ok()).collect();
					persist!(this, cx);
				}),
				cx.subscribe_in(&length_input, window, |this, state, event, window, cx| {
					if matches!(event, InputEvent::Change) {
						if let Ok(len) = state.read(cx).value().parse::<usize>() {
							this.data.configs.length = clamp_length!(this.data.dates, len, this.offset);
							set_input!(this, length_input, set_value, this.data.configs.length.to_string(), window, cx);
							persist!(this, cx);
						}
					}
				}),
				cx.subscribe_in(&offset_input, window, |this, state, event, window, cx| {
					if matches!(event, InputEvent::Change) {
						if let Ok(offset) = state.read(cx).value().parse::<usize>() {
							this.offset = offset.min(this.data.dates.len().saturating_sub(1));
							this.data.configs.length = clamp_length!(this.data.dates, this.data.configs.length, this.offset);
							set_input!(this, length_input, set_value, this.data.configs.length.to_string(), window, cx);
							set_input!(this, offset_input, set_value, this.offset.to_string(), window, cx);
							persist!(this, cx);
						}
					}
				}),
			],
			data,
			date,
			offset,
			calendar,
			weight_input,
			sleep_input,
			awake_input,
			spend_input,
			length_input,
			offset_input,
		};

		app.sync_inputs(window, cx);
		app
	}
}

impl Render for App {
	fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let keys: Vec<String> = self.data.dates.keys().rev().skip(self.offset).take(self.data.configs.length).rev().cloned().collect();

		let weight_avg = Self::avg(keys.iter().map(|d| self.data.dates[d].weight));
		let sleep_avg = Self::avg(keys.iter().map(|d| Self::check_sleep(self.data.dates[d].sleep)));
		let awake_avg = Self::avg(keys.iter().map(|d| self.data.dates[d].awake));
		let spend_avg = Self::avg(keys.iter().map(|d| self.data.dates[d].spend.iter().sum::<f64>()));

		let weight: Vec<_> = keys.iter().map(|d| (d.clone(), if self.data.dates[d].weight == 0. { weight_avg } else { self.data.dates[d].weight })).collect();
		let sleep: Vec<_> = keys
			.iter()
			.map(|d| {
				let day = &self.data.dates[d];
				let sleep = Self::check_sleep(day.sleep);
				(d.clone(), sleep, day.awake - sleep, day.awake)
			})
			.collect();
		let spend: Vec<_> = keys.iter().map(|d| (d.clone(), self.data.dates[d].spend.iter().sum::<f64>())).collect();

		let w_max = weight.iter().map(|d| d.1).fold(f64::NEG_INFINITY, f64::max) + 0.5;
		let w_min = weight.iter().map(|d| d.1).fold(f64::INFINITY, f64::min) - 0.5;

		h_flex()
			.gap_3()
			.p(MIDDLE)
			.size_full()
			.bg(cx.theme().background)
			.text_color(cx.theme().foreground)
			.font_family("Maple Mono NF")
			.child(
				v_flex()
					.py(px(RATIO * 8.))
					.w(px(RATIO * 40.))
					.h_full()
					.items_center()
					.justify_between()
					.child(v_flex().w_full().items_center().child(head!("TODAY IS")).w(relative(0.8)).child(Calendar::new(&self.calendar).w_full().border_0().bg(cx.theme().background).shadow_md()))
					.child(
						v_flex()
							.w_full()
							.items_center()
							.gap_2()
							.child(head!("WRITE DAILY"))
							.child(data_input!("AVG WEIGHT", format!("{:.2}", weight_avg), input!(cx, &self.weight_input)))
							.child(data_input!("AVG SLEEP", Self::num_to_time(sleep_avg), time_input!(cx, &self.sleep_input)))
							.child(data_input!("AVG AWAKE", Self::num_to_time(awake_avg), time_input!(cx, &self.awake_input)))
							.child(data_input!("AVG SPEND", format!("{:.2}", spend_avg), input!(cx, &self.spend_input))),
					)
					.child(v_flex().w_full().items_center().gap_2().child(head!("SETTING")).child(input!(cx, &self.length_input)).child(input!(cx, &self.offset_input))),
			)
			.child(
				v_flex()
					.id("charts")
					.flex_1()
					.h_full()
					.gap_3()
					.overflow_y_scroll()
					.child(chart!(cx, area!(cx, weight.clone(), "WEIGHT", |d| d.1).y_domain(w_min, w_max)))
					.child(chart!(
						cx,
						CandlestickChart::new(sleep.clone()).bullish(cx.theme().chart_1).x(|d| d.0.clone()).open(|d| d.1).high(|d| d.1.max(d.3)).low(|d| d.1.min(d.3)).close(|d| d.3).tick_margin(2).tooltip_content(|d, _, _| {
							let f = |l: &str, v: f64| format!("{l}  {}", App::num_to_time(v));
							v_flex().gap_1().child(f("AWAKE   ", d.3)).child(f("SLEEP   ", d.1)).child(f("DURATION", d.2))
						})
					))
					.child(chart!(cx, area!(cx, spend, "SPEND", |d| (d.1 * 100.).round() / 100.))),
			)
	}
}
