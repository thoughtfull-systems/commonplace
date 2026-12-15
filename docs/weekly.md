# Weekly routine commands

The [local API](api.md) accepts the same requests from all clients. Dates use the device’s local calendar. For tests in an isolated library, pass `today` as `YYYY-MM-DD` and `now-time` as `HH:MM`. A future `today` can create real Keep occurrences when you list notes. Use `preview` to inspect dates without changing the library.

## Recurring tasks

Create a monthly series with a scheduled date two days before each deadline.

```json
{"op":"series","body":"Pay bill","mode":"keep","every":1,"unit":"month","start-on":"2026-12-31","scheduled-offset":-2,"due-offset":0}
```

The response is a series note. Supply `project` for a series in the project’s space. Otherwise the device default applies. The first task exists immediately. Omit both offsets for an undated task. A zero offset sets the corresponding date to the recurrence date.

- `keep` creates all outstanding cycles, including tasks scheduled early. Clearing the last open task creates the next one.
- `jump` skips missed cycles and uses the next matching date after completion or skip.
- `interval` counts from the actual completion or skip date.

Use a positive `every` and a `unit` of `day`, `week`, `month` or `year`. For monthly and yearly calendar rules, a missing day falls on the last day of that month. Later months use the original day again.

| Request | Result |
| --- | --- |
| `{"op":"preview","mode":"keep","every":1,"unit":"month","start-on":"2026-12-31","count":3}` | `{"dates":["2026-12-31","2027-01-31","2027-02-28"]}` |
| `{"op":"preview","id":"SERIES","count":5}` | Dates after the last generated occurrence. Interval previews assume completion on the planned date. |
| `{"op":"list","series":"SERIES"}` | Occurrences in date order with `series`, `recurrence-on`, `skipped` and optional `comment`. |
| `{"op":"series","id":"SERIES","due-offset":null}` | Change the rule for future tasks. Keep the original start date and project. Use `edit` to update the Markdown template. |
| `{"op":"update","id":"TASK","completed":true,"comment":"Paid online"}` | Completed task. |
| `{"op":"skip","id":"TASK","comment":"Already covered"}` | Closed task with `skipped` set. |

An ordinary task update can reschedule an occurrence independently of its series. Use the series or its parent project to move the whole history. Archive a series to pause generation.

## Journals

Create a journal with a fixed morning prompt and a random afternoon prompt.

```json
{"op":"journal","body":"Daily log","questions":[{"label":"Notes","type":"prose"},{"label":"Hours","type":"number"}],"prompts":[{"time":"08:00"},{"time":"13:00","until":"17:00"}]}
```

Both arrays are optional. To edit, supply the journal’s `id`. Preserve the IDs of existing questions, choices and prompts. The core assigns IDs to new ones. Use `edit` for the body.

| Type | Answer |
| --- | --- |
| `prose` | Markdown below a suggested heading. Leave it out of `answers`. |
| `text`, `number`, `yes-no` | String, number, boolean respectively. |
| `scale` | Number between the question’s `min` and `max` inclusive. |
| `duration`, `time` | Nonnegative minutes or a local `HH:MM` string respectively. |
| `choice` | ID from the question’s `choices` array of objects with a label and ID. |

`{"op":"prompts"}` returns the latest prompt due today for each active journal if still outstanding. Optionally specify a `space`. Each object in `prompts` has an `id`, `journal`, `title`, `time` and `entry-on`. A prompt can be answered, snoozed or skipped.

```json
{"op":"prompt","journal":"JOURNAL","prompt":"PROMPT","action":"snooze","minutes":15}
{"op":"prompt","journal":"JOURNAL","prompt":"PROMPT","action":"skip"}
```

Start a draft for today or pass an explicit date. The response contains `body`, `questions` and `entry-on`. All answers are optional. Omit `prompt` to write an independent entry.

```json
{"op":"draft","journal":"JOURNAL","entry-on":"2026-12-15"}
{"op":"entry","journal":"JOURNAL","entry-on":"2026-12-15","body":"A good walk","answers":{"QUESTION":1.5},"prompt":"PROMPT"}
```

Entries go straight to the parent’s space. To edit an entry, supply its `id`, `journal` and the replacement fields. An optional `expected` guards the Markdown version. Supplied answers replace the full answer map. Each entry retains its original questions. Use `list` with `journal` for one journal or `kind` set to `entry` for a unified timeline, newest dates first.

## Spaced review

The queue accepts any combination of these filters. Use `linked-from` to review a handpicked collection of notes linked from a memo.

```json
{"op":"queue","query":"gardening","kind":"memo","space":"SPACE","linked-from":"MEMO"}
{"op":"save_filter","name":"Drafts","filter":{"query":"draft","kind":"memo"}}
{"op":"filters"}
{"op":"queue","saved":"Drafts"}
{"op":"delete_filter","name":"Drafts"}
```

The device-local filter list contains `name` and `filter` pairs. A `project` filter selects its tasks. Set `include-dated` to true to include scheduled, due and recurring tasks. Inbox, archived, completed, trashed and suspended notes stay out of the queue.

The response’s `notes` array is already in session order. The effective `review-date` is the stored `review-on` date or today for new notes. Oldest days come first. Each day is shuffled once. Keep this array for the duration of the session. Skip locally or stop at any point without writing a rating.

```json
{"op":"rate","id":"NOTE","mode":"writing","response":"fruitful"}
{"op":"suspend","id":"NOTE","suspended":true}
{"op":"history","id":"NOTE"}
```

Writing uses `fruitful` for sooner and `unfruitful` for later. Learning uses `hard` for sooner and `easy` for later. Both update a single FSRS-7 memory state using Again and Good with 90% target retention and at least one day between scheduled reviews. Rating returns the updated note. History records the original mode, response, `reviewed-on` date, `reviewed-at` timestamp in milliseconds, `interval` in days and next `review-on` date. Resume with `suspended` set to false to preserve that schedule.
