/**
 * The detail page of one statistics chart over a day, a week, a month or a
 * year, which can be switched and stepped through. A day shows its values over
 * the day, longer periods a column per day or month, with the exact numbers in
 * tables below. A night of sleep shows how long it spent in each stage.
 */

import { chart, donut, forgetCharts } from "/js/charts.js";
import { html, number } from "/js/format.js";
import { language } from "/js/i18n.js";
import { requireAccount, setUpSync, t, typeName } from "/js/account.js";
import { setUpDatePicker } from "/js/date-picker.js";
import { localDay } from "/js/filters.js";
import {
  ACTIVITY_METRICS,
  HEALTH_CHARTS,
  activitySeries,
  card,
  detailLink,
  hours,
  intoBuckets,
  makeBuckets,
  parseDay,
  tiles,
  withTimes,
} from "/js/statistics.js";

const PERIODS = ["day", "week", "month", "year"];
/** The columns of each period: a day has none, since it shows the day as a line. */
const COLUMNS = { week: "day", month: "day", year: "month" };
/** Parameters of the page itself. The others are the activity filters of the statistics. */
const OWN_PARAMETERS = ["metric", "period", "date"];

const statusElement = document.querySelector("#statistics-status");
const titleElement = document.querySelector("#detail-title");
const periodElement = document.querySelector("#detail-period");
const noteElement = document.querySelector("#detail-note");
const periodButtons = [...document.querySelectorAll("#detail-periods button")];
const previousButton = document.querySelector("#detail-previous");
const nextButton = document.querySelector("#detail-next");
const picker = setUpDatePicker(periodElement, document.querySelector("#detail-calendar"), { onPick: (time) => show(time) });
const tilesElement = document.querySelector("#detail-tiles");
const cardsElement = document.querySelector("#detail-cards");

const params = new URLSearchParams(location.search);
const key = params.get("metric");
const activityMetric = Object.hasOwn(ACTIVITY_METRICS, key) ? ACTIVITY_METRICS[key] : null;
const healthChart = HEALTH_CHARTS.find(({ detail }) => detail && detail === key) ?? null;
const filters = new URLSearchParams([...params].filter(([name]) => !OWN_PARAMETERS.includes(name)));

const timeFormat = new Intl.DateTimeFormat(language, { hour: "2-digit", minute: "2-digit" });
const dayFormat = new Intl.DateTimeFormat(language, { day: "numeric", month: "short", year: "numeric" });

await requireAccount();

let period = PERIODS.includes(params.get("period")) ? params.get("period") : "week";
/** The first and the last day of the period shown. */
let first = null;
let last = null;
/** The day that switching periods keeps in view, so that a week, then its year, then a month comes back to that week's month. */
let anchor = null;
let data = null;
/** For a night of sleep: when it began and ended, and its score or `null`. */
let night = null;
let score = null;
let pending = null;

/** The period of `size` that the day `time` lies in, as its first and last day. */
function periodAround(size, time) {
  const start = new Date(time);
  if (size === "week") start.setDate(start.getDate() - ((start.getDay() + 6) % 7));
  if (size === "month") start.setDate(1);
  if (size === "year") start.setMonth(0, 1);
  return [start.getTime(), step(size, start.getTime(), 1) - 1];
}

/** The day `count` periods of `size` after `time`, set by the calendar so that a change of the clocks does not matter. */
function step(size, time, count) {
  const date = new Date(time);
  if (size === "day") date.setDate(date.getDate() + count);
  if (size === "week") date.setDate(date.getDate() + 7 * count);
  if (size === "month") date.setMonth(date.getMonth() + count);
  if (size === "year") date.setFullYear(date.getFullYear() + count);
  return date.getTime();
}

function periodName() {
  if (period === "day") {
    return new Date(first).toLocaleDateString(language, { weekday: "long", day: "numeric", month: "long", year: "numeric" });
  }
  if (period === "week") return dayFormat.formatRange(new Date(first), new Date(last));
  if (period === "month") return new Date(first).toLocaleDateString(language, { month: "long", year: "numeric" });
  return String(new Date(first).getFullYear());
}

/** Shows the period of the current size around the day `time`. */
function show(time) {
  anchor = time;
  [first, last] = periodAround(period, time);
  last = parseDay(localDay(last));
  params.set("period", period);
  params.set("date", localDay(first));
  history.replaceState(history.state, "", `${location.pathname}?${params}${location.hash}`);
  for (const button of periodButtons) button.setAttribute("aria-pressed", String(button.dataset.period === period));
  periodElement.textContent = periodName();
  picker.update(period, first, last);
  // Nothing lies ahead of today.
  nextButton.disabled = step(period, first, 1) > Date.now();
  load();
}

const date = params.get("date");
if ((!activityMetric && !healthChart) || !/^\d{4}-\d{2}-\d{2}$/.test(date ?? "")) {
  statusElement.textContent = t("This chart has no detail page.");
  previousButton.disabled = nextButton.disabled = true;
} else {
  const metric = activityMetric ?? healthChart;
  titleElement.textContent = t(metric.title);
  document.title = `${t(metric.title)} · ${document.title}`;
  noteElement.hidden = !(activityMetric && filters.size > 0);
  for (const button of periodButtons) {
    button.addEventListener("click", () => {
      const from = period;
      period = button.dataset.period;
      // A day out of a longer period is its newest one that has begun.
      show(period === "day" && from !== "day" ? Math.min(last, parseDay(localDay(Date.now()))) : anchor);
    });
  }
  previousButton.addEventListener("click", () => move(-1));
  nextButton.addEventListener("click", () => move(1));
  setUpSync(load);
  show(parseDay(date));
}

/** Steps `count` periods on, keeping the anchor's place in its period where the new one has it. */
function move(count) {
  const start = step(period, first, count);
  const moved = step(period, anchor, count);
  show(periodAround(period, moved)[0] === start ? moved : start);
}

async function load() {
  pending?.abort();
  const request = new AbortController();
  pending = request;
  statusElement.textContent = t("Loading…");
  const range = new URLSearchParams({ from: localDay(first), to: localDay(last) });
  try {
    if (activityMetric) {
      const response = await fetch(`/api/statistics/activities?${new URLSearchParams([...filters, ...range])}`, {
        signal: request.signal,
      });
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      data = withTimes((await response.json()).activities);
    } else {
      const forNight = isSleepNight();
      const [response, nightResponse] = await Promise.all([
        fetch(`/api/statistics/health?${range}`, { signal: request.signal }),
        forNight && fetch(`/api/statistics/sleep?${new URLSearchParams({ day: localDay(first) })}`, { signal: request.signal }),
      ]);
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      if (nightResponse && !nightResponse.ok) throw new Error(`HTTP ${nightResponse.status}`);
      const { metrics } = await response.json();
      night = forNight ? await nightResponse.json() : null;
      score = metrics.sleep_score?.[0]?.[1] ?? null;
      data = Object.fromEntries(
        [...healthChart.metrics, ...(healthChart.averages ?? [])]
          .filter(([name]) => metrics[name]?.length)
          .map(([name]) => [name, metrics[name].map(([day, value]) => [parseDay(day), value])]),
      );
    }
  } catch (error) {
    if (error.name !== "AbortError") statusElement.textContent = t("Could not load statistics. Is the API running?");
    return;
  }
  statusElement.textContent = "";
  render();
}

function render() {
  forgetCharts(cardsElement);
  cardsElement.replaceChildren();
  tilesElement.replaceChildren();
  if (activityMetric) {
    if (period === "day") activityDay();
    else activityPeriod();
  } else if (isSleepNight()) {
    sleepNight();
  } else if (period === "day") {
    healthDay();
  } else {
    healthPeriod();
  }
}

function wideCard(title, subtitle) {
  const body = card(cardsElement, title, subtitle);
  body.parentElement.classList.add("wide");
  return body;
}

/** A table of exact values. Cells are text or elements, and `footer` is a last row set apart. */
function valueTable(container, headers, rows, footer) {
  // Numbers line up on the right, while the first column and those with links are text.
  const isText = headers.map((_, index) => index === 0 || rows.some((cells) => cells[index] instanceof Node));
  const cell = (name, content, index) => {
    const element = html(name, isText[index] ? "text" : null);
    element.append(content);
    return element;
  };
  const table = html("table", "detail-table");
  const head = html("tr");
  headers.forEach((header, index) => head.append(cell("th", header, index)));
  const thead = html("thead");
  thead.append(head);
  const body = html("tbody");
  for (const cells of rows) {
    const row = html("tr");
    cells.forEach((content, index) => row.append(cell("td", content, index)));
    body.append(row);
  }
  table.append(thead, body);
  if (footer) {
    const foot = html("tfoot");
    const row = html("tr");
    footer.forEach((content, index) => row.append(cell("td", content, index)));
    foot.append(row);
    table.append(foot);
  }
  const scroller = html("div", "detail-table-wrapper");
  scroller.append(table);
  container.append(scroller);
}

function link(text, href) {
  const anchor = html("a", null, text);
  anchor.href = href;
  return anchor;
}

const activityName = (activity) => activity.name || typeName(activity.activity_type);
const activityLink = (activity) => link(activityName(activity), `/?${new URLSearchParams({ activity: activity.id })}`);
const total = (values) => values.reduce((sum, value) => sum + (value ?? 0), 0);

/** The rows of a column chart's values, one per bucket, each linked to its own detail page. */
function bucketRows(buckets, series, format, withTotal) {
  return buckets.map((bucket, index) => {
    const values = series.map(({ values }) => values[index]);
    const cells = [link(bucket.label, bucketLink(bucket)), ...values.map((value) => (value == null ? "–" : format(value)))];
    if (withTotal) cells.push(values.every((value) => value == null) ? "–" : format(total(values)));
    return cells;
  });
}

/** A day or a month of the period, which opens on its own. */
const bucketLink = (bucket) => detailLink(key, bucket, COLUMNS[period], filters);

/** The columns of the period, one per day or month. */
function periodBuckets() {
  return makeBuckets(first, last, COLUMNS[period]);
}

/** The buckets that have begun, which an average counts, so that the rest of this week does not lower it. */
const begun = (buckets) => Math.max(1, buckets.filter(({ time }) => time <= Date.now()).length);

function activityPeriod() {
  const metric = activityMetric;
  const size = COLUMNS[period];
  const counted = data.filter((activity) => metric.value(activity) != null);
  const buckets = periodBuckets();
  const series = activitySeries(metric, data, buckets);
  const sum = total(counted.map(metric.value));
  tiles(tilesElement, [
    ["Total", metric.format(sum)],
    [t("Average per {size}", { size: t(size) }), metric.format(sum / begun(buckets))],
    ["Activities", counted.length.toLocaleString(language)],
  ]);
  if (counted.length === 0) {
    statusElement.textContent = t("No activities in this period.");
    return;
  }
  const subtitle = t(metric.byType ? "Per {size}, by activity type" : "Per {size}", { size: t(size) });
  chart(wideCard(metric.title, subtitle), {
    kind: "columns",
    stacked: true,
    buckets,
    series,
    format: metric.format,
    label: t(metric.title),
    link: bucketLink,
    table: false,
    trim: false,
  });

  const withTotal = series.length > 1;
  valueTable(
    wideCard("Values", subtitle),
    [t(size === "day" ? "Day" : "Period"), ...series.map(({ name }) => name), ...(withTotal ? [t("Total")] : [])],
    bucketRows(buckets, series, metric.format, withTotal),
    [t("Total"), ...series.map(({ values }) => metric.format(total(values))), ...(withTotal ? [metric.format(sum)] : [])],
  );
  valueTable(
    wideCard("Activities"),
    [t("Day"), t("Activity"), t(metric.name)],
    counted.map((activity) => [dayFormat.format(activity.time), activityLink(activity), metric.format(metric.value(activity))]),
  );
}

/** "2026-04-02 18:00:00" as a time, or `null`. */
function localTime(text) {
  const match = /^(\d{4})-(\d{2})-(\d{2})[ T](\d{2}):(\d{2})(?::(\d{2}))?/.exec(text ?? "");
  if (!match) return null;
  const [year, month, day, hour, minute, second = 0] = match.slice(1).map(Number);
  return new Date(year, month - 1, day, hour, minute, second).getTime();
}

/** One day: the total as it grows over the day, as each activity adds to it from its start to its end. */
function activityDay() {
  const metric = activityMetric;
  const end = new Date(first);
  end.setDate(end.getDate() + 1);
  const dayEnd = end.getTime();
  const counted = data
    .filter((activity) => metric.value(activity) != null)
    .map((activity) => ({ ...activity, start: localTime(activity.started_local) ?? first }))
    .sort((a, b) => a.start - b.start);
  const sum = total(counted.map(metric.value));
  tiles(tilesElement, [
    ["Total", metric.format(sum)],
    ["Activities", counted.length.toLocaleString(language)],
  ]);
  if (counted.length === 0) {
    statusElement.textContent = t("No activities on this day.");
    return;
  }

  const points = [[first, 0]];
  let sofar = 0;
  for (const activity of counted) {
    // Activities that overlap add up one after the other.
    const start = Math.max(activity.start, points.at(-1)[0]);
    const stop = Math.min(dayEnd, Math.max(start, activity.start + (activity.duration_s ?? 0) * 1000));
    if (start > points.at(-1)[0]) points.push([start, sofar]);
    sofar += metric.value(activity);
    points.push([stop, sofar]);
  }
  const now = Math.min(Date.now(), dayEnd);
  if (now > points.at(-1)[0]) points.push([now, sofar]);

  chart(wideCard(metric.title, "Added up over the day"), {
    kind: "line",
    series: [{ name: t(metric.name), slot: 1, values: points }],
    format: metric.format,
    label: t(metric.title),
    times: { range: [first, dayEnd], format: (time) => timeFormat.format(time) },
    maxGap: Infinity,
    table: false,
  });
  valueTable(
    wideCard("Values", "Each activity of the day"),
    [t("Start"), t("Activity"), t(metric.name)],
    counted.map((activity) => [
      activity.started_local ? timeFormat.format(activity.start) : "–",
      activityLink(activity),
      metric.format(metric.value(activity)),
    ]),
    [t("Total"), "", metric.format(sum)],
  );
}

/** The health metrics of the chart that have values, with their slots in it. */
function healthSeries() {
  return healthChart.metrics
    .map(([name, label], index) => ({ key: name, name: t(label), slot: index + 1 }))
    .filter(({ key: name }) => data[name]);
}

/** The label of a metric's tile: the chart's title alone, or with the metric's name if it has several. */
function tileLabel(name, label) {
  return healthChart.metrics.length > 1 ? t(label, { name }) : t(label, { name: t(healthChart.title) });
}

function healthPeriod() {
  const size = COLUMNS[period];
  const present = healthSeries();
  if (present.length === 0) {
    statusElement.textContent = t("Nothing saved for this period. Select Sync to save your data from Garmin.");
    return;
  }
  const { format } = healthChart;
  const average = (name) => total(data[name].map(([, value]) => value)) / data[name].length;
  tiles(tilesElement, [
    // Metrics of their own that the chart leaves out, like the time asleep.
    ...(healthChart.averages ?? [])
      .filter(([name]) => data[name])
      .map(([name, label]) => [t("Ø {name}", { name: t(label) }), format(average(name))]),
    ...present.flatMap(({ key: name, name: label }) => [
      // A total of some, like hours of sleep, means nothing.
      ...(healthChart.totals === false ? [] : [[tileLabel(label, "{name}"), format(total(data[name].map(([, value]) => value)))]]),
      [tileLabel(label, "Ø {name}"), format(average(name))],
    ]),
  ]);
  const buckets = periodBuckets();
  const series = present.map(({ key: name, name: label, slot }) => ({
    name: label,
    slot,
    values: intoBuckets(buckets, data[name], healthChart.sum),
  }));
  const subtitle =
    size === "day" || healthChart.sum ? t("Per {size}", { size: t(size) }) : t("Average per day, per {size}", { size: t(size) });
  chart(wideCard(healthChart.title, subtitle), {
    kind: "columns",
    stacked: healthChart.stacked,
    buckets,
    series,
    format,
    label: t(healthChart.title),
    link: bucketLink,
    table: false,
    trim: false,
  });
  valueTable(
    wideCard("Values", subtitle),
    [t(size === "day" ? "Day" : "Period"), ...series.map(({ name }) => name)],
    bucketRows(buckets, series, format, false),
  );
}

/** Garmin keeps one value a day of these, so a single day has no chart, only its values. */
function healthDay() {
  const present = healthSeries();
  if (present.length === 0) {
    statusElement.textContent = t("Nothing saved for this day.");
    return;
  }
  const { format } = healthChart;
  tiles(
    tilesElement,
    present.map(({ key: name, name: label }) => [
      healthChart.metrics.length > 1 ? label : t(healthChart.title),
      format(total(data[name].map(([, value]) => value))),
    ]),
  );
  const body = wideCard("Values", "Garmin saves this value once a day, so there is nothing to show within the day.");
  valueTable(
    body,
    [t("Value"), t("Amount")],
    present.map(({ key: name, name: label }) => [label, format(total(data[name].map(([, value]) => value)))]),
  );
}

/** Whether the page shows a single night of sleep, which has its own view. */
function isSleepNight() {
  return healthChart?.detail === "sleep" && period === "day";
}

/**
 * A night of sleep: a donut of the time in each stage with the sleep score in
 * its middle. Garmin files the night under the day it ended on, and keeps no
 * timeline of its stages.
 */
function sleepNight() {
  // From the deepest stage around to awake, like the columns of the other periods stack.
  const amounts = healthChart.metrics.map(([metric, label], index) => ({
    name: t(label),
    slot: index + 1,
    awake: metric === "awake_h",
    value: data[metric] ? total(data[metric].map(([, value]) => value)) : 0,
  }));
  if (total(amounts.map(({ value }) => value)) === 0) {
    statusElement.textContent = t("Nothing saved for this day.");
    return;
  }
  const asleep = total(amounts.filter(({ awake }) => !awake).map(({ value }) => value));
  const bedtime = localTime(night?.start);
  const wakeUp = localTime(night?.end);
  tiles(tilesElement, [
    ["Asleep", hours(asleep)],
    ...(score == null ? [] : [["Sleep score", number()(score)]]),
    ...(bedtime == null ? [] : [["Fell asleep", timeFormat.format(bedtime)]]),
    ...(wakeUp == null ? [] : [["Woke up", timeFormat.format(wakeUp)]]),
  ]);
  donut(wideCard("Distribution", "Time in each stage"), {
    items: amounts.map(({ name, slot, value }) => ({ name, slot, value, text: hours(value) })),
    center: score == null ? { value: hours(asleep), label: t("Asleep") } : { value: number()(score), label: t("Sleep score") },
    label: t("Distribution"),
  });
}
