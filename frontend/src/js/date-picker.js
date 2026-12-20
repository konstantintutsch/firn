/**
 * A pop-up calendar to jump to a period: the days of a month for a day or a
 * week, the months of a year for a month, and twelve years for a year.
 */

import { html } from "/js/format.js";
import { language, t } from "/js/i18n.js";

/** A Monday, from which the names of the weekdays are taken. */
const MONDAY = new Date(2024, 0, 1);
const YEARS = 12;

const dayOf = (date) => new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();

/**
 * Opens `popup` below `button`. `onPick` gets the first day of the chosen
 * cell. `update` tells it the period shown, as its size and first and last day.
 */
export function setUpDatePicker(button, popup, { onPick }) {
  let period = "week";
  let first = Date.now();
  let last = Date.now();
  /** The month, year or first of twelve years that the calendar shows. */
  let view = null;

  const header = html("div", "date-picker-header");
  const previous = html("button", "icon-button");
  const next = html("button", "icon-button");
  const title = html("strong", null);
  title.setAttribute("aria-live", "polite");
  for (const [element, label, step] of [[previous, "Previous", -1], [next, "Next", 1]]) {
    element.type = "button";
    element.setAttribute("aria-label", t(label));
    element.title = t(label);
    // The same icons as the arrows beside the period, so that they look alike.
    const icon = document.querySelector(step < 0 ? "#detail-previous svg" : "#detail-next svg");
    element.append(icon.cloneNode(true));
    element.addEventListener("click", () => {
      view = move(view, step);
      render();
    });
  }
  header.append(previous, title, next);
  const grid = html("div", "date-picker-grid");
  popup.append(header, grid);

  function move(time, step) {
    const date = new Date(time);
    if (period === "month") date.setFullYear(date.getFullYear() + step);
    else if (period === "year") date.setFullYear(date.getFullYear() + step * YEARS);
    else date.setMonth(date.getMonth() + step);
    return date.getTime();
  }

  function startOfView(time) {
    const date = new Date(time);
    if (period === "year") return new Date(Math.floor(date.getFullYear() / YEARS) * YEARS, 0, 1).getTime();
    if (period === "month") return new Date(date.getFullYear(), 0, 1).getTime();
    return new Date(date.getFullYear(), date.getMonth(), 1).getTime();
  }

  /** A cell for the period from `start` to `end`, with its `text`. */
  function cell(text, start, end, { label, outside = false } = {}) {
    const element = html("button", "date-picker-cell", text);
    element.type = "button";
    if (label) element.setAttribute("aria-label", label);
    const today = dayOf(new Date());
    element.disabled = start > today;
    element.classList.toggle("outside", outside);
    element.classList.toggle("today", start <= today && today <= end);
    const chosen = start <= last && end >= first;
    element.classList.toggle("chosen", chosen);
    if (chosen) element.setAttribute("aria-current", "date");
    element.addEventListener("click", () => {
      close();
      onPick(start);
    });
    return element;
  }

  function render() {
    grid.replaceChildren();
    grid.dataset.period = period;
    const start = new Date(view);
    if (period === "year") {
      const year = start.getFullYear();
      title.textContent = `${year}–${year + YEARS - 1}`;
      for (let index = 0; index < YEARS; index++) {
        grid.append(cell(String(year + index), new Date(year + index, 0, 1).getTime(), new Date(year + index, 11, 31).getTime()));
      }
    } else if (period === "month") {
      const year = start.getFullYear();
      title.textContent = String(year);
      for (let month = 0; month < 12; month++) {
        const date = new Date(year, month, 1);
        grid.append(
          cell(date.toLocaleDateString(language, { month: "short" }), date.getTime(), new Date(year, month + 1, 0).getTime(), {
            label: date.toLocaleDateString(language, { month: "long", year: "numeric" }),
          }),
        );
      }
    } else {
      title.textContent = start.toLocaleDateString(language, { month: "long", year: "numeric" });
      for (let day = 0; day < 7; day++) {
        const date = new Date(MONDAY);
        date.setDate(MONDAY.getDate() + day);
        const name = html("span", "date-picker-weekday", date.toLocaleDateString(language, { weekday: "short" }));
        name.setAttribute("aria-hidden", "true");
        grid.append(name);
      }
      // Whole weeks from the Monday on or before the first of the month.
      const date = new Date(start);
      date.setDate(date.getDate() - ((date.getDay() + 6) % 7));
      const month = start.getMonth();
      do {
        const row = html("div", "date-picker-week");
        for (let day = 0; day < 7; day++, date.setDate(date.getDate() + 1)) {
          const time = date.getTime();
          row.append(
            cell(String(date.getDate()), time, time, {
              label: date.toLocaleDateString(language, { weekday: "long", day: "numeric", month: "long", year: "numeric" }),
              outside: date.getMonth() !== month,
            }),
          );
        }
        grid.append(row);
      } while (date.getMonth() === month);
    }
    next.disabled = move(view, 1) > Date.now();
  }

  function open() {
    view = startOfView(first);
    render();
    popup.hidden = false;
    // Centered below the button, but moved over to stay 16px inside the window.
    popup.style.setProperty("--shift", "0px");
    const box = popup.getBoundingClientRect();
    const shift = Math.max(16 - box.left, Math.min(0, innerWidth - 16 - box.right));
    popup.style.setProperty("--shift", `${shift}px`);
    button.setAttribute("aria-expanded", "true");
    (grid.querySelector(".chosen:not(:disabled)") ?? grid.querySelector("button:not(:disabled)"))?.focus();
  }

  function close({ refocus = true } = {}) {
    if (popup.hidden) return;
    popup.hidden = true;
    button.setAttribute("aria-expanded", "false");
    if (refocus) button.focus();
  }

  button.setAttribute("aria-haspopup", "dialog");
  button.setAttribute("aria-expanded", "false");
  button.addEventListener("click", () => (popup.hidden ? open() : close()));
  popup.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      close();
    }
  });
  document.addEventListener("pointerdown", (event) => {
    if (!popup.hidden && !popup.contains(event.target) && !button.contains(event.target)) close({ refocus: false });
  });
  popup.addEventListener("focusout", (event) => {
    if (event.relatedTarget && !popup.contains(event.relatedTarget) && event.relatedTarget !== button) {
      close({ refocus: false });
    }
  });

  return {
    update(size, start, end) {
      period = size;
      first = start;
      last = end;
      if (!popup.hidden) {
        view = startOfView(first);
        render();
      }
    },
  };
}
