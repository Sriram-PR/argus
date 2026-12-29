# Using argus

argus has two parts: the **tray app**, which runs the checks on a timer, sends notifications and handles Keep awake and the Copilot key; and the **window**, which you open by clicking the tray dot.

## Tray

The dot is grey before the first check, light when everything is as you set it, and orange when something changed back or there's a new finding.

Right-click for **Open argus**, **Check now**, **Open data folder**, **Keep awake**, **Copilot key as Right Ctrl** and **Quit (stop watching)**.

Checks run every hour by default (Settings → Check every). The next check is always one interval after the latest one, including one you started yourself. While a full-screen game runs, a due check waits 10 minutes at a time.

## Notifications

Each notification is one line, shown under argus's own name. Clicking one opens the window on the matching tab, even after argus was restarted. You get one when:

- a check newly goes wrong or something new is found,
- something has stayed wrong for a day (a reminder),
- the Windows Update pause ends within 3 days (or ended in the last week),
- a newer release is available,
- about once a month, to say argus is still running.

Turn them off in **Settings → Notifications**.

## The window

Tabs are in the sidebar on the left, with the count of new findings beside **findings**. Under them are the current state (*All clear* or how many problems), when argus last checked and when it checks next, and **check now**. Small actions are icons; hover one to see its name.

## Overview

The window opens here.

- **Status:** *All clear.* or how many problems there are, with when argus last checked and when it checks next.
- **Check grid:** one square per check, a row per group, with a key underneath: white is fine, red needs attention (changed back or couldn't run), an outline is muted. Hover a square for its name; click it to open Checks filtered to it.
- **Check runs:** each check run of the last 7 days as a tick, taller and red where problems were found. Hover a tick for its time and result. The history starts with the first check after updating to this version.
- **Figures:** new findings, days the Windows Update pause has left, time since Defender's last full scan, and hardware errors in the last 30 days. Click one to go to its tab.
- **Keep awake** and **Leftover folders** below, each opening its tab.

## Checks

Groups where every check is fine fold into one line, such as *UPDATES  6 fine*; click to open them. A group with a problem opens by itself, and typing in the filter opens all of them.

Problems also appear at the top under **Needs attention**, each with a **Fix…** button where a fix exists. A fix shows the exact PowerShell it will run before you confirm; admin fixes show the Windows admin prompt. With two or more scripted fixes, **Fix all…** puts them in one script with one confirmation and at most one admin prompt. Each fix runs on its own, so one failing doesn't stop the rest. Fixes that open Settings aren't included. The speaker icon (**Mute**) hides a check's notifications while it keeps being checked. Hover a check to see what it reads.

## Findings

Things that appeared since the last check:

| finding | what it means |
|---|---|
| New app set to start with Windows | a new startup entry |
| New Store app installed | a Store app that wasn't there before |
| Removed app downloaded / installed / added to the default apps | Windows brought back a Store app listed in `[watch]` |
| Driver updated / New driver installed | a non-Microsoft driver changed version or appeared |
| New service / New scheduled task | with the program it runs and who signed it; Windows' own, signed by Microsoft and inside the Windows folder or under `\Microsoft\`, are skipped |
| Hardware error | Windows logged a hardware error (WHEA), such as a corrected CPU error |

Dismiss them one by one or all at once; **show dismissed** brings them back into view.

## Maintenance

- **Defender:** real-time protection, definitions version and age, last quick and full scan, and how many detections are in its history. **Quick scan**, **Full scan** and **Update definitions** run as you, with no admin prompt.
- **Windows Update:** when the pause ends and how updates install (for example *notify before downloading* when set by policy), with a link to Windows Update settings.
- **Hardware:** hardware errors Windows logged in the last 30 days.
- **Gaming:** Game Mode, Game Bar recording and hardware-accelerated GPU scheduling, each with a link to its Settings page.
- **Drivers:** non-Microsoft drivers with maker, version and date. The main hardware shows by default; **show all** lists software components, system devices and USB too.

## Cleanup

Opening the tab scans for folders left behind by apps you've removed: top-level folders in AppData (Roaming, Local and `Local\Programs`), ProgramData, both Program Files folders, and the dot-folders in your user folder. A folder is left out if an installed program, a driver, a service, a running app or a folder on your PATH uses it, or if it's one of Windows' own.

Check each folder before deleting it: some belong to apps that are still installed but don't register themselves. For each folder:

- The folder icon (**Open folder**) shows it in Explorer.
- The crossed-out eye (**Ignore**) hides it from future scans. **Ignored → show** lists them, each with an eye icon to stop ignoring it.
- The bin (**Move to the Recycle Bin…**) moves it to the Recycle Bin after a confirm. Folders outside your user folder need admin.

**Recently deleted** lists folders argus moved to the Recycle Bin, each with an undo arrow (**Restore**), which puts it back where it was. Once you empty the Recycle Bin they can't be restored.

## Log

**important** (the default) hides routine lines such as *argus started*. **all**, **problems**, **new** and **fixes & maintenance** filter further, and the box filters by text. The same message repeated in a row shows once with a count (`×12`). The file icon opens `argus.log`.

## Settings

Check timing, gaming, Keep awake, notifications, the Copilot key, startup, updates, and credits and licences. See [Gaming, Keep awake and the Copilot key](gaming-and-keyboard.md) for the details of those settings.
