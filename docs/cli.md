# Commonplace CLI

Run `commonplace --help` for the command list. Use a note ID or its
`commonplace:note/ID` URI anywhere a command expects a note. Commands that
change a note print its URI, so the result can go straight into a shell variable.

## From capture to project

```sh
garden=$(commonplace capture 'Plan the winter garden')
topic=$(commonplace create memo 'Gardening')
commonplace link "$topic" "$garden"
commonplace inbox
commonplace convert "$garden" task
commonplace execute
commonplace convert "$garden" project
commonplace plan
order=$(commonplace create task 'Order seeds' --project "$garden")
sow=$(commonplace create task 'Sow seeds' --project "$garden")
commonplace wait "$sow" --blocked-by "$order"
commonplace list --project "$garden"
commonplace print "$sow"
commonplace complete "$order"
commonplace backlinks "$garden"
```

`capture` always saves a memo in this device’s default space and puts it in
Inbox. To keep it as a memo, use `process ID`. To make it a task or project,
use `convert ID task` or `convert ID project`. Conversion clears Inbox and
keeps the original ID, Markdown and incoming links. You can also promote a task
to a project. A task serving as a prerequisite must be released with
`unwait` on each dependent note before promotion.

Use `create memo`, `create task` or `create project` for items that should skip
Inbox. Add any existing note to Inbox with `requeue ID`. Use `queue ID` and
`unqueue ID` for the separate planning queue.

## Web articles

To correct a web clip’s byline, run `commonplace update ARTICLE_ID --authors '["Taylor Turner"]'`. Supply the complete list of authors in order. The correction updates search and syncs without rewriting the Markdown.

Run `commonplace import cover.png --article ARTICLE_ID` to restore a missing lead image. This puts the picture under the title and saves it with the article in the same space.

Use `commonplace list --kind article` to find [Firefox clips](../firefox/README.md). Run `commonplace list --linked-from ARTICLE_ID` to see the images embedded in a clip, or `commonplace list --kind file --include-owned` to include them alongside standalone files. Use `commonplace promote-image IMAGE_ID` to keep a picture independently. Its existing links and embeds still work.

## Work and dates

Use these fields on `create`, `convert` or `update` for tasks and projects.
Pass `-` as the value of an optional field to clear it.

| Option | Effect |
| --- | --- |
| `--project ID` | Assign a task to a project. Use `--project -` to detach it. |
| `--status active\|someday\|maybe` | Choose its GTD list. This field is required, with a default of active. |
| `--scheduled-on YYYY-MM-DD` | Keep the item out of Execute until this date. |
| `--due-on YYYY-MM-DD` | Record a deadline. |
| `--waiting-for TEXT` | Wait for an external event. Equivalent to `wait ID REASON`. |
| `--blocked-by ID` | Wait on one task. Equivalent to `wait ID --blocked-by TASK`. |

Each wait replaces the previous wait. Use `unwait ID` to clear either kind.
Completing a prerequisite lifts the block. Reopening it reinstates the block.
Use `complete ID` and `reopen ID` on tasks and projects. Finishing the last
task keeps the project open until you complete it yourself.

```sh
commonplace update "$sow" --scheduled-on 2027-02-01 --due-on 2027-02-07
commonplace execute --today 2027-02-01
commonplace review
commonplace update "$sow" --scheduled-on - --due-on -
commonplace reorder "$sow" up
```

`execute` shows available standalone tasks and projects with an available
next action. Project tasks appear individually once scheduled or due. Each
task uses its own dates and status. `plan` shows the planning queue and
active projects with no next action. `review` groups work for GTD review,
including upcoming dates and waits.

## Find and read notes

`list`, `search`, `inbox`, `execute`, `plan`, `review` and `backlinks ID` accept
optional word prefixes. Combine them with `--kind memo|article|task|project|series|journal|entry|file|highlight`,
`--space ID`, `--project ID`, `--series ID`, `--journal ID`, `--backlinks ID` or
`--linked-from ID`. The last filter selects the targets of a note’s Markdown
links. Use `--today YYYY-MM-DD` to evaluate a view as of a chosen date. Use
`list --view trash` to see deleted items. Other views are `all`, `inbox`,
`execute`, `plan` and `review`.

- `list --project ID` shows tasks in project order. To change that order, use
  `reorder TASK up` or `reorder TASK down`.
- `link FROM TO` appends `[[ID]]` to the source Markdown unless it already
  links to the target. Use `links ID` for outgoing URIs and `backlinks ID`
  for notes that reference this one. Edit the Markdown to remove a link.
- `show ID` prints the exact Markdown. `print ID` adds the project brief when
  the note is a project task. `open ID` opens it in the desktop app.

## Import and open files

```sh
paper=$(commonplace import ~/Downloads/paper.pdf)
commonplace show "$paper"
commonplace list --kind file
commonplace open "$paper"
commonplace list --kind highlight
xdg-open "$(commonplace open-file "$paper")"
```

`import PATH` copies the file into the default space and creates a file note in
the library. Supply `--name NAME`, `--mime TYPE`, or `--body TEXT` to override the
file name, media type, or Markdown note. The file note's body is editable in
the same way as any note.

Opening a PDF note in the desktop app opens its reader. Highlights appear in
the regular note listing and can be searched, edited, reviewed, or moved with
the same commands as other notes. A highlight's Markdown contains a source link
to its location in the PDF.

`open-file ID` prints a local path to an attachment ready to open, fetching the
file from a paired peer when needed. `--json open-file ID` also supplies the
file name, media type and size. Edits made in another application to the
materialized copy do not overwrite the stored attachment.

## Spaces and groups

`spaces` marks the default space with a star. Use `create-space NAME` to
create another space and `default SPACE` to change the device default.
`rename-space SPACE NAME` changes the name on devices that sync that space.
Use `status` to find the paired device’s full public key. Run
`rename-device DEVICE NAME` to give it a local name, or pass an empty
name to show its ID again.
`attachment-mode SPACE full|on-demand` sets how attachments in this
space replicate to this device. Full replication downloads all available
attachments; on-demand downloads a file when you open it. Use `status`
to see attachment counts and confirmation status for your paired devices.
A task created with `--project ID` always starts in the project’s space.
To assign an existing task to a project in a different space, detach it
from any current project and move it to the destination first.

- `move ID SPACE` keeps the ID. Moving a project moves all of its tasks,
  including completed ones. A note connected only by Markdown stays put.
- `copy ID` creates a new note in the same space. A copied project has fresh,
  incomplete tasks. Markdown links still point to the original targets.
- `archive ID` and `trash ID` include a project’s tasks. `unarchive ID` and
  `restore ID` leave independently archived or trashed tasks alone. Archived
  notes remain searchable.

## Recurring tasks

Preview a rule before saving it. For example, a utility bill recurs on the
last day of long months and the nearest available day in shorter ones.

```sh
commonplace preview --mode keep --every 1 --unit month --start-on 2027-01-31 --count 4
bill=$(commonplace series 'Pay utilities' --mode keep --every 1 --unit month \
  --start-on 2027-01-31 --scheduled-offset -2 --due-offset 0)
commonplace list --series "$bill"
commonplace preview --id "$bill" --count 4
```

Choose a positive `--every` and a `--unit` of `day`, `week`, `month` or `year`.
Add `--project ID` to create the series inside a project.

- `keep` creates a task for each missed cycle.
- `jump` skips missed dates and resumes on the original calendar pattern.
- `interval` counts from the day you complete or skip an occurrence.

Commonplace creates the first task immediately. Its recurrence date identifies
the cycle. Use `--scheduled-offset 0` to defer work until that date or a
negative number of days to start earlier. Omit both offsets for an undated
task. Use `series --id SERIES --due-offset -` to clear a future due offset.

Use `complete TASK --comment 'Paid early'` or `skip TASK --comment 'On holiday'`
with an occurrence ID from `list --series SERIES`. Comments are optional.
`update TASK --scheduled-on DATE` changes just that task. Use `edit SERIES TEXT`
to change the Markdown copied into future tasks and `series --id SERIES --mode jump`
to change the rule. The start date stays fixed. `preview` calculates future
dates without adding tasks.

## Journals

This example uses `jq` to read a question ID and build a numeric answer.

```sh
log=$(commonplace journal 'Daily log' \
  --questions '[{"label":"Reflections","type":"prose"},{"label":"Hours slept","type":"number"}]' \
  --prompts '[{"time":"08:00"},{"time":"13:00","until":"17:00"}]')
hours=$(commonplace --json draft "$log" | jq -r '.questions[1].id')
answers=$(jq -nc --arg id "$hours" '{($id):7.5}')
{ commonplace draft "$log"
  printf '\nFinished the garden plan.\n'
} | commonplace entry "$log" - --answers "$answers"
commonplace list --journal "$log"
```

`draft JOURNAL` prints an editable Markdown template with headings for prose
questions. `entry JOURNAL` uses that template if you omit the body. Use
`--entry-on YYYY-MM-DD` on both commands for a backdated entry. Entries go in
their journal’s space and skip Inbox. Use `list --kind entry` for all journals
in date order.

`--answers` takes a JSON object keyed by question ID. Leave any question
unanswered by omitting its key. Supply a string for `text`, a number for
`number`, minutes for `duration`, `"HH:MM"` for `time`, and `true` or `false`
for `yes-no`. A `scale` question declares `min` and `max` and takes a number in
that range. A `choice` question declares `choices` such as
`[{"label":"Rain"},{"label":"Sun"}]`. Answer with the chosen ID from
`--json draft JOURNAL`. Use `entry JOURNAL --id ENTRY --answers JSON` to
replace the entire answer object. Include `--expected HASH` to check the
Markdown version before changing an existing entry.

`prompts [--space ID]` prints the journal ID, prompt occurrence ID, date,
time and journal title. A schedule with `time` and `until` chooses a time
inside that window each day. Act on a pending prompt with
`entry JOURNAL --prompt PROMPT`, `snooze JOURNAL PROMPT MINUTES` or
`skip-prompt JOURNAL PROMPT`.

To edit a journal definition, read its current arrays with `--json get JOURNAL`.
Keep the generated IDs on existing questions, choices and prompts. Pass the
revised arrays to `journal --id JOURNAL --questions JSON --prompts JSON`.
Existing entries keep their original questions.

## Spaced review

```sh
collection=$(commonplace create memo 'Writing this month')
draft=$(commonplace create memo 'How I plan a winter garden')
commonplace link "$collection" "$draft"
commonplace save-filter Drafts --linked-from "$collection" --kind memo
commonplace spaced --saved Drafts
commonplace session --saved Drafts --mode writing
```

`spaced` lists due notes. `session` starts an interactive review. Both accept
word prefixes, `--linked-from ID`, `--backlinks ID`, `--kind KIND`, `--space ID`,
`--project ID`, `--journal ID`, `--series ID` and `--include-dated`. Inbox,
completed, archived and trashed items stay out. Include dated tasks explicitly
to review scheduled, due or recurring work. Use `--saved NAME` in place of
a filter. `filters` and `delete-filter NAME` manage this device’s saved filters.

A session holds one shuffled queue, oldest due day first. The prompt shows
elapsed time, progress and the current review date. Enter a key and press
Return. Writing is the default. Use `--mode learning` to start in learning mode.

| Key | Writing | Learning |
| --- | --- | --- |
| `1` | Fruitful, sooner | Easy, later |
| `2` | Skip this session | Skip this session |
| `3` | Unfruitful, later | Hard, sooner |

Use `m` to switch modes, `r` to reload the note or `q` to stop. Press `e` to
open a draft with `VISUAL` or `EDITOR`. Set the variable to an executable
that waits until you finish editing. The CLI checks the original version
before saving and keeps the draft if another edit intervened.

For scripts, use `--json spaced` once to fix the session order, then
`rate ID fruitful|unfruitful|easy|hard` for each rating. To skip, continue
without rating. All filters and modes share one schedule and `history ID`.
`suspend ID` pauses review everywhere until `resume ID`.

Use `--today YYYY-MM-DD` on routine commands that evaluate dates. Prompt
listing, snoozing and skipping also accept `--now-time HH:MM`. Date overrides
can create actual recurring tasks or record ratings. Use an isolated
`COMMONPLACE_HOME` for experiments.

## Scripting

Use `--json` before the command to get structured results. For example,
`commonplace --json get "$sow"` returns the note with its body and version.
Lists return a `notes` array. Review rows include a `section`. For a project
task, `--json print` adds the project note under `project-brief`.

Use `-` for the text of `capture`, `create` or `edit` to read Markdown from
stdin, including trailing newlines. On `create` and list commands, `--`
ends option parsing. With `edit ID --expected HASH -`, the command fails
if a newer local edit changed the body. See the [local API](api.md) for a
guarded editing example and response fields.

The CLI connects to the local desktop or headless instance, starting one if
needed. Set `COMMONPLACE_HOME` to isolate another library. To run the
command-line workflow test against a built executable in a disposable home,
use `python3 tests/follow_through.py target/debug/commonplace`. Run
`python3 tests/weekly.py target/debug/commonplace` for recurrence, journals
and spaced review. The [weekly API](weekly.md) describes their response fields.
