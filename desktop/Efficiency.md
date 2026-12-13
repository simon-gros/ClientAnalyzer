# RuneScape efficiency

Select an RS3 profile, start a session, then open **Efficiency**. To explore without a game, use **Settings → Preview sample session**, then **Efficiency**.

## Panel readings

Keep RuneMetrics visible with English `XP XP/h ETA` headings. ClientCapture starts at the `runemetrics` rectangle in `profiles/runescape3/base.json`. If detection fails it checks overlapping crops on the left and right edges, one every other poll. A match needs two compatible readings at the same position; three misses restart search. Resizing resets the search. This adapts Screen Watcher's edge scan, not its entire layout model: backpack and chat still need their own correctly measured regions. For a centrally positioned panel set the initial crop to cover it. Remove the `runemetrics` entry to disable the extra OCR work.

The first XP row supplies XP, XP/hour and time to level. Gain, drops and GP/hour require the separate `Gain Drops GP/h` header and three values. A dash means unavailable. Compact K/M/B amounts are expanded. These numbers reflect the game's panel, not necessarily the period since you clicked Start. They are never added to chat-derived rewards or used to trigger the dashboard XP goal. Search crops do not emit raw OCR text.

## Backpack cycles

Fishing, woodcutting and thieving expose backpack counts. The engine estimates slots per minute and time to full from the recent occupancy slope. The dashboard starts a cycle on the first new high, measures gathering until the last gain, then treats a drop of at least three slots confirmed by another valid poll as a possible bank. A cycle needs at least two timed gains. Gaps over five minutes reset an unfinished cycle. A bank is inferred: dropping or consuming items can look similar. Stack growth is not an increase in occupied slots.

Active throughput divides gained slots by gathering time; effective throughput includes the interval from last gain to the detected bank. Transit share is that interval divided by total cycle time. This does not measure the return trip after the bank. Suggested warning lead is the mean observed transit interval, with a five-second minimum; it does not edit profiles.

## Diagnostics and history

Live signals and the event log distinguish blank (30 uniform frames) and unchanged (120 repeated comparisons) regions. Static content alone is not proof of failure. Blank regions can raise a Windows notification once per episode. The moving RuneMetrics search crop is excluded.

Enable **Settings → Save local session summaries** to save completed live runs of at least ten seconds under `%LOCALAPPDATA%\ClientAnalyzer\sessions`. The last eight for the selected profile are shown. Summaries contain time, profile and numeric totals, not chat, screenshots or item names. Disabling history stops saving and hides prior runs without deleting the files. Sample and replay sessions are excluded.

## Verification

After the Release build, run `tests\PanelReplay.ps1` in PowerShell with English Windows OCR installed. It generates an off-origin test panel, verifies six fields, and checks that an ambiguous ETA is omitted. Run the desktop `--self-test` for cycle boundaries, history isolation, replay and tray checks. Synthetic fixtures do not establish accuracy on every live interface scale or font.
