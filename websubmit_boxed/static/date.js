// Shared date and time code for every page. Served at /assets/date.js from
// the binary (routes/assets.rs), so all themes get this same copy.
//
// The server sends every moment in UTC (see helpers/datetime.rs); this shows
// and edits them in the viewer's timezone.
//
//   * Display: a template writes
//       <time class="local-time">{{ value }}</time>
//     where the value is RFC 3339 in UTC ("2026-09-17T15:00:00Z"), the one
//     format the server sends times in. Every such element is rewritten in the
//     viewer's timezone, e.g. "Thu, Sep 17, 2026, 11:00 AM EDT"; without
//     scripts it stays as sent. A `data-seconds` attribute adds the seconds,
//     as submission times have: next to an 11:00:00 deadline, "11:00" would
//     hide that 11:00:30 is late.
//
//   * Editing: a picker is
//       <input type="datetime-local" class="utc-datetime-picker" data-utc-input="ID" required />
//       <input type="hidden" id="ID" name="..." value="(RFC 3339 in UTC; empty on an add form)" />
//     The picker is filled from the hidden input in the viewer's timezone,
//     and when its form is submitted the hidden input is set to the picked
//     moment in UTC, which is what the server reads. Any element with the
//     class `local-timezone` shows the viewer's timezone name.
//
//   * Deadlines: an element with `data-disabled-after="(RFC 3339 in UTC)"`,
//     such as a submit button, is disabled if the page is loaded after that
//     moment. The server's check on submission is what enforces the deadline.
(function () {
  "use strict";

  var DISPLAY_FORMAT = {
    weekday: "short", year: "numeric", month: "short", day: "numeric",
    hour: "numeric", minute: "2-digit", timeZoneName: "short"
  };

  function pad(n) {
    return String(n).padStart(2, "0");
  }

  // The viewer's timezone, e.g. "America/New_York".
  function timezoneName() {
    return Intl.DateTimeFormat().resolvedOptions().timeZone;
  }

  // A Date as a datetime-local value ("2026-09-17T11:00"), in local time.
  function toPickerValue(date) {
    return date.getFullYear() + "-" + pad(date.getMonth() + 1) + "-" + pad(date.getDate()) +
      "T" + pad(date.getHours()) + ":" + pad(date.getMinutes());
  }

  // A datetime-local value, which has no offset and so is local time, as
  // RFC 3339 in UTC.
  function fromPickerValue(value) {
    return new Date(value).toISOString();
  }

  function localizeTimes(root) {
    (root || document).querySelectorAll("time.local-time").forEach(function (element) {
      var date = new Date(element.textContent.trim());
      var format = Object.assign({}, DISPLAY_FORMAT);
      if (element.hasAttribute("data-seconds")) {
        format.second = "2-digit";
      }
      element.textContent = date.toLocaleString(undefined, format);
    });
  }

  function showTimezoneNames(root) {
    (root || document).querySelectorAll(".local-timezone").forEach(function (element) {
      element.textContent = "(" + timezoneName() + ")";
    });
  }

  function setUpPickers(root) {
    (root || document).querySelectorAll("input.utc-datetime-picker").forEach(function (picker) {
      var utc = document.getElementById(picker.getAttribute("data-utc-input"));
      // Empty only on a form for something that has no time yet, such as a
      // new lecture.
      if (utc.value) {
        picker.value = toPickerValue(new Date(utc.value));
      }
      picker.form.addEventListener("submit", function () {
        utc.value = fromPickerValue(picker.value);
      });
    });
  }

  function disableAfterDeadlines(root) {
    (root || document).querySelectorAll("[data-disabled-after]").forEach(function (element) {
      if (new Date(element.getAttribute("data-disabled-after")) < new Date()) {
        element.disabled = true;
      }
    });
  }

  function run() {
    localizeTimes(document);
    showTimezoneNames(document);
    setUpPickers(document);
    disableAfterDeadlines(document);
  }

  window.WebSubmitDate = {
    timezoneName: timezoneName,
    toPickerValue: toPickerValue,
    fromPickerValue: fromPickerValue,
    localizeTimes: localizeTimes,
    disableAfterDeadlines: disableAfterDeadlines
  };

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", run);
  } else {
    run();
  }
})();
