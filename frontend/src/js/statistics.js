/** What the statistics page and the detail page of one of its charts share. */

import { number, unit } from "/js/format.js";
import { language } from "/js/i18n.js";
import { t, typeName } from "/js/account.js";
import { localDay } from "/js/filters.js";
import { distanceUnit, toDistance } from "/js/units.js";

export const DAY_MS = 86_400_000;
/** Activity types that get their own color in the distance chart. The rest are "Other". */
const MAX_TYPES = 3;

export const hours = (value) => {
  const minutes = Math.round(value * 60);
  return `${Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, "0")} h`;
};

/**
 * The health charts, each shown only if Garmin had data for one of its metrics.
 * `detail` names its detail page, and `totals: false` leaves out the totals there.
 * `averages` are further metrics that its detail page shows the average of.
 */
export const HEALTH_CHARTS = [
  {
    title: "Sleep",
    subtitle: "Per night, by stage",
    kind: "columns",
    stacked: true,
    format: hours,
    metrics: [
      ["deep_sleep_h", "Deep"],
      ["light_sleep_h", "Light"],
      ["rem_sleep_h", "REM"],
      ["awake_h", "Awake"],
    ],
    detail: "sleep",
    totals: false,
    averages: [["sleep_h", "Asleep"]],
  },
  { title: "Sleep score", kind: "line", format: number(), metrics: [["sleep_score", "Score"]] },
  {
    title: "Heart rate variability",
    subtitle: "Overnight average, in ms",
    kind: "line",
    format: unit(0, "ms"),
    metrics: [
      ["hrv", "Last night"],
      ["hrv_weekly", "7-day average"],
    ],
  },
  {
    title: "Resting heart rate",
    kind: "line",
    format: unit(0, "bpm"),
    metrics: [
      ["resting_heart_rate", "Resting"],
      ["resting_heart_rate_7d", "7-day average"],
    ],
  },
  {
    title: "Stress",
    subtitle: "Daily average, from 0 to 100",
    kind: "line",
    format: number(),
    metrics: [["stress", "Stress"]],
  },
  {
    title: "Body Battery",
    kind: "line",
    format: number(),
    metrics: [
      ["body_battery_high", "Highest"],
      ["body_battery_low", "Lowest"],
    ],
  },
  {
    title: "Steps",
    subtitle: "Per day",
    kind: "columns",
    format: number(),
    metrics: [["steps", "Steps"]],
    detail: "steps",
  },
  {
    title: "Intensity minutes",
    subtitle: "Total per period",
    kind: "columns",
    stacked: true,
    sum: true,
    format: unit(0, "min"),
    metrics: [
      ["moderate_intensity_minutes", "Moderate"],
      ["vigorous_intensity_minutes", "Vigorous"],
    ],
    detail: "intensity",
  },
  {
    title: "Floors",
    subtitle: "Per day",
    kind: "columns",
    format: number(),
    metrics: [
      ["floors", "Climbed"],
      ["floors_descended", "Descended"],
    ],
    detail: "floors",
  },
  {
    title: "Calories",
    subtitle: "Per day",
    kind: "columns",
    format: unit(0, "kcal"),
    metrics: [["calories", "Total"]],
    detail: "calories",
  },
  { title: "Weight", kind: "line", format: unit(1, "kg"), metrics: [["weight_kg", "Weight"]] },
  { title: "Body fat", kind: "line", format: unit(1, "%"), metrics: [["body_fat_percent", "Body fat"]] },
  {
    title: "Blood oxygen",
    kind: "line",
    format: unit(0, "%"),
    metrics: [
      ["spo2", "Average"],
      ["lowest_spo2", "Lowest"],
    ],
  },
  {
    title: "Respiration",
    subtitle: "Breaths per minute while awake",
    kind: "line",
    format: unit(1, "brpm"),
    metrics: [["respiration", "Awake"]],
  },
  {
    title: "Fitness age",
    kind: "line",
    format: unit(1, "years"),
    metrics: [
      ["fitness_age", "Fitness age"],
      ["chronological_age", "Age"],
    ],
  },
];

/**
 * The activity charts with a detail page. `value` is what an activity adds to
 * the total, or `null` if it has none. `byType` gives each activity type a color.
 */
export const ACTIVITY_METRICS = {
  distance: {
    title: "Distance",
    name: "Distance",
    value: (activity) => (activity.distance_m ? toDistance(activity.distance_m) : null),
    format: unit(1, distanceUnit),
    byType: true,
  },
  time: {
    title: "Training time",
    name: "Time",
    value: (activity) => (activity.duration_s ?? 0) / 3600,
    format: hours,
  },
  load: {
    title: "Training load",
    name: "Load",
    value: (activity) => activity.training_load ?? null,
    format: number(),
  },
};

export function parseDay(text) {
  const [year, month, day] = text.split("-").map(Number);
  return new Date(year, month - 1, day).getTime();
}

/** The size of buckets that suits a period: days for a month, weeks for half a year, and months beyond. */
export function bucketSize(first, last) {
  const span = (last - first) / DAY_MS;
  return span <= 45 ? "day" : span <= 200 ? "week" : "month";
}

/** Buckets of `size` from the day `first` to the day `last`, each with the `time` it starts at. */
export function makeBuckets(first, last, size = bucketSize(first, last)) {
  const start = new Date(first);
  if (size === "week") start.setDate(start.getDate() - ((start.getDay() + 6) % 7));
  if (size === "month") start.setDate(1);
  if (size === "year") start.setMonth(0, 1);
  const buckets = [];
  for (const date = start; date.getTime() <= last; ) {
    const time = date.getTime();
    let label, short;
    if (size === "day") {
      label = date.toLocaleDateString(language, { weekday: "short", day: "numeric", month: "short" });
      short = date.toLocaleDateString(language, { day: "numeric", month: "short" });
      date.setDate(date.getDate() + 1);
    } else if (size === "week") {
      short = date.toLocaleDateString(language, { day: "numeric", month: "short" });
      label = t("Week of {day}, {year}", { day: short, year: date.getFullYear() });
      date.setDate(date.getDate() + 7);
    } else if (size === "month") {
      label = date.toLocaleDateString(language, { month: "long", year: "numeric" });
      short = date.toLocaleDateString(language, { month: "short", year: "2-digit" });
      date.setMonth(date.getMonth() + 1);
    } else {
      label = short = String(date.getFullYear());
      date.setFullYear(date.getFullYear() + 1);
    }
    buckets.push({ time, label, short });
  }
  buckets.size = size;
  return buckets;
}

/** The last bucket that starts at or before `time`, or -1. A binary search, since it runs once per value. */
function bucketIndex(buckets, time) {
  let low = 0;
  let high = buckets.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (buckets[middle].time <= time) low = middle + 1;
    else high = middle;
  }
  return low - 1;
}

/** Sums or averages `[time, value]` pairs into the buckets. */
export function intoBuckets(buckets, points, sum) {
  const totals = new Array(buckets.length).fill(0);
  const counts = new Array(buckets.length).fill(0);
  for (const [time, value] of points) {
    const index = bucketIndex(buckets, time);
    if (index < 0) continue;
    totals[index] += value;
    counts[index] += 1;
  }
  return totals.map((total, index) => (counts[index] === 0 ? null : sum ? total : total / counts[index]));
}

/** The activities with a day, with that day's `time`. */
export function withTimes(activities) {
  return activities.filter(({ day }) => day).map((activity) => ({ ...activity, time: parseDay(activity.day) }));
}

/**
 * The column series of an activity metric: the total per bucket, or for
 * distance one series for each of the types with the most of it, and "Other".
 */
export function activitySeries(metric, dated, buckets) {
  const counted = dated.filter((activity) => metric.value(activity) != null);
  const sumUp = (activities) =>
    intoBuckets(buckets, activities.map((activity) => [activity.time, metric.value(activity)]), true);
  if (counted.length === 0) return [];
  if (!metric.byType) return [{ name: t(metric.name), slot: 1, values: sumUp(counted) }];

  const totals = new Map();
  for (const activity of counted) {
    totals.set(activity.activity_type, (totals.get(activity.activity_type) ?? 0) + metric.value(activity));
  }
  // Colors follow the type: the types with the most in the period, in a fixed order.
  const topTypes = [...totals.entries()]
    .filter(([, total]) => total > 0)
    .sort((a, b) => b[1] - a[1])
    .slice(0, MAX_TYPES)
    .map(([type]) => type);
  const series = topTypes.map((type, index) => ({
    name: typeName(type),
    slot: index + 1,
    values: sumUp(counted.filter((activity) => activity.activity_type === type)),
  }));
  const others = counted.filter((activity) => !topTypes.includes(activity.activity_type));
  if (others.length > 0) series.push({ name: t("Other"), slot: topTypes.length + 1, values: sumUp(others) });
  return series;
}

/**
 * The link to the detail page of `metric` over a bucket of `size`, like a
 * week. `filters` are the activity filters of the API, which the page keeps.
 */
export function detailLink(metric, bucket, size, filters = new URLSearchParams()) {
  const params = new URLSearchParams([...filters].filter(([name]) => name !== "from" && name !== "to"));
  params.set("metric", metric);
  params.set("period", size);
  params.set("date", localDay(bucket.time));
  return `/stats/detail/?${params}`;
}

export function card(container, title, subtitle) {
  const element = document.createElement("article");
  element.className = "card";
  const heading = document.createElement("h3");
  heading.textContent = t(title);
  element.append(heading);
  if (subtitle) {
    const text = document.createElement("p");
    text.className = "muted";
    text.textContent = t(subtitle);
    element.append(text);
  }
  const body = document.createElement("div");
  element.append(body);
  container.append(element);
  return body;
}

export function tiles(container, items) {
  container.replaceChildren(
    ...items.map(([label, value]) => {
      const tile = document.createElement("div");
      tile.className = "tile";
      const name = document.createElement("span");
      name.className = "muted";
      name.textContent = t(label);
      const figure = document.createElement("strong");
      figure.textContent = value;
      tile.append(name, figure);
      return tile;
    }),
  );
}
