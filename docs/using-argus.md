# Using argus

argus has two parts: the **tray app**, which runs the checks on a timer, sends notifications and handles Keep awake and the Copilot key; and the **window**, which you open by clicking the tray dot.

## Undo

Removing a check, stopping or restarting a watch, skipping an app update and dismissing a finding or update report each show a message with **Undo**, which reverses it. The item also stays where it was with the opposite button, so it can be reversed later too.

## Tray

The square is grey before the first check, white when everything is as you set it, and red when something changed back, couldn't be checked, or there's a new finding.

Right-click for **Open argus**, **Check now**, **Open data folder**, **Keep awake**, **Copilot key as Right Ctrl** and **Quit (stop watching)**.

Checks run every hour by default (Settings → Check every). The next check is always one interval after the latest one, including one you started yourself. While a full-screen game runs, a due check waits 10 minutes at a time.

## Notifications

Each notification is one line, shown under argus's own name. Clicking one opens the window on the matching section, even after argus was restarted. A check sends at most one: the most important item as its headline, and anything else named after it (*also: Windows Update*). You get one when:

- a check newly goes wrong or something new is found,
- something has stayed wrong for a day (a reminder),
- the Windows Update pause ends within 3 days (or ended in the last week),
- a newer release is available,
- about once a month, to say argus is still running (**Monthly still-running notice** turns this one off).

**Quiet hours**, 23:00 to 08:00 unless you change them, hold notifications back; when they end, one notification sums up what came in. Game warnings and the graphics switch notice still show straight away, since they're about what you're doing. All of this is in **Settings → General**.

Inside the window, results show as small cards in the bottom-right corner. A result fades after 8 seconds on screen, or 12 when it has **Undo**; hovering over it holds it. Failures show in the warning colour and stay until you close them. When a script prints more than its one-line result, such as **Update all**, **Show details** opens what it printed. While something runs, its button reads what it's doing (*scanning…*, *updating…*). If it's still going after 2 seconds, a card shows how long it has been running and the last thing it printed; closing that card doesn't stop it. A check you start from the window reports the same news its notification would, such as a pause running out or an update report.

## Home

The window opens here, with the sections in a sidebar on the left. The first time, it opens at 60% of the screen's width and height; after that it opens at the size it had when you last closed it. **(?)** at the top right of every section opens that part of this guide on GitHub, for the version you're running, and an **(i)** beside a heading explains it when you hover over it. The headline says **All clear.** or how many problems there are, naming up to three of them with **Fix** and **Mute** (more than three: **and N more** opens Checks). Below it, **Check runs** shows the last 7 days in a box, one tick per hour: short and faint when no check ran, normal when a check ran and all was fine, tall and in the warning colour when one found problems. Hover a tick for its hour. Then eight figures: new findings, the Windows Update pause, Defender, free space on C:, apps that start with Windows, graphics, turbo on battery and disk health. Click a figure to go to its section.

## Checks

Groups where every check is fine fold into one line, such as **Updates** *6 fine*; click to open them. The group argus puts Tweaks' watch checks in shows as **Tweaks**. A group with a problem opens by itself, and typing in the filter opens all of them.

Problems also appear at the top under **Needs attention**, each with a **Fix** button where a fix exists. A fix shows the exact PowerShell it will run before you confirm; admin fixes show the Windows admin prompt. When it finishes, a card in the corner says how it went. With two or more scripted fixes, **Fix all** puts them in one script with one confirmation and at most one admin prompt. Each fix runs on its own, so one failing doesn't stop the rest. Fixes that open Settings aren't included. **Accept** is for a setting you changed on purpose: the check then expects it as it is now. It's there for registry values, services, known folders and settings-file values, and your checks are backed up first. **Mute** hides a check's notifications while it keeps being checked. Hover a check to see what it reads.

**Add check** builds a check. Pick what to watch: a **service** and how it should start; a **registry value** (enter the key and value, read its current value and adjust what it should be; for a value that isn't set, choose whether it should stay unset or be set to a value, a whole number being compared as a number); a **scheduled task** that should stay off, from the list of tasks on the PC; **free space** on a fixed drive, with the least it should have; a **program** that should stay uninstalled, by part of its name as Settings > Apps shows it; a **process** that shouldn't be running, by its file name; or a **Store app** that should stay removed, by its package name (pick one installed now, or type the name of one you removed). A Store app joins the *Removed Store apps stay removed* check, the same one Preinstalled apps uses; if it's still installed, that check reports it until you remove it. Startup apps are watched from the Apps page instead. New checks go in the group *My checks*. **Edit** (on hover) changes a check's name, group, note and what it expects, such as a registry value's number or a service's start type; the check keeps its mutes and history, and your checks are backed up first. **Remove** (on hover) takes any check out after a confirm, backing your checks up first. A removed check stays in its group, struck through, with **Add back** and **Forget** (the last 30 removed are kept).

## Findings

Things that appeared since the last check:

| finding | what it means |
|---|---|
| New app set to start with Windows | a new startup entry |
| New Store app installed | a Store app that wasn't there before |
| Removed app downloaded / installed / added to the default apps | Windows brought back a Store app listed in `[watch]` |
| Driver updated / rolled back / New driver installed | a non-Microsoft driver changed version or appeared |
| Driver removed or replaced by a Microsoft one | a non-Microsoft driver is gone, usually swapped for a Microsoft driver by Windows Update |
| New service / New scheduled task | with the program it runs and who signed it; Windows' own, signed by Microsoft and inside the Windows folder or under `\Microsoft\`, are skipped, and so are the tasks Windows creates under `\SoftLanding\` for its tips, which run no program |
| Hardware error | Windows logged a hardware error (WHEA), such as a corrected CPU error. For a processor error it names the core and the CPU numbers Task Manager shows, such as *on P-core 5 (CPUs 10 and 11)*, counting cores from 0; Windows itself logs the processor's internal APIC ID, which doesn't match those numbers |
| Blue screen | the stop code, named for common ones (for example `0x133 DPC_WATCHDOG_VIOLATION`) |
| Unexpected shutdown | Windows restarted without shutting down cleanly, such as after a freeze or power loss; left out when a blue screen explains it |
| Graphics driver stopped responding and recovered | the driver Windows had to reset, the brief black screen some games cause |
| App crashed | per app, with how many times since the last check and the part of it that failed |
| Disk health changed | Windows now reports a different health for a disk, such as Healthy to Warning |
| PC woke itself / PC woke from sleep | the PC woke from sleep without you: a wake timer (with the task or app that set it, and **Turn off wake timers**, which needs admin), a network adapter or other device (with **Open Device Manager**, where the device's *Allow this device to wake the computer* is), or no recorded cause. Wakes through the power button, lid, keyboard, mouse or USB aren't listed, as that's usually you |

Dismiss them one by one or all at once; **show dismissed** brings them back into view.

**After Windows updates** lists the last 5 Windows updates (Defender's signature updates and Store app updates are left out). Updates installed within 3 hours of each other count as one. Each lists the check changes and findings above that argus found after the install, up to the first check after the next restart, or for an hour when no restart is needed. When the list isn't empty, a notification says how many there were. They were found after the update, which doesn't prove the update caused them. **Dismiss** hides a finished report (**Dismiss all** includes them), and **show dismissed** brings them back.

## Apps

Like System, each section is one line with its status and main button; click it to open the list. In the lists, a row's buttons are faint until you hover over it.

**Startup apps** shows how many start with Windows and how many are off. It lists everything set to start with Windows (from the Run keys and Startup folders, the same list as Task Manager's Startup apps), for you or for all users. **Turn off** and **Turn on** flip the same switch Task Manager uses; the app and its entry stay. An app you turn off that's running now keeps running until you close it; one you turn on starts at your next sign-in. Entries for all users need admin. An app argus watches is marked *watched*. For an app you've turned off, **Watch** adds a check so argus tells you if it turns back on.

**Preinstalled apps** lists the common apps that come with Windows or the PC and are installed for your account, in three groups: from Microsoft (Copilot, News, Weather, Clipchamp, Teams, Outlook (new), Phone Link and others), from other companies (promoted apps and games such as Candy Crush, TikTok or Netflix) and from the PC maker (HP, Dell, Acer, ASUS and Samsung promo, registration and support-info apps). A short note beside some says what removing it costs, such as "PC Game Pass games install through it" on the Xbox app. Game Bar and the Xbox sign-in parts aren't listed, because games use them. Neither are PC-maker apps that control the hardware or bring driver and BIOS updates, such as Lenovo Vantage, MyASUS, Armoury Crate or MSI Center. Tick the ones you don't want and press **Remove N** on the section's line. After a confirm, argus removes them for all accounts and from the default apps new accounts get (this needs admin). It then adds each removed app to `removed_store_apps` in `[watch]` and to the **Removed Store apps stay removed** check, creating that check if needed, so you hear about it if Windows brings one back. You can reinstall any of them from the Microsoft Store.

Removed apps are folded under **show N removed**. Each is marked *removed, watched*, with **Open in Store** (a Store search for it, to reinstall) and **Stop watching**, which takes it off the `[watch]` list and the check so a reinstalled app isn't reported as back. The check goes too once nothing is left in it. An app you stopped watching stays as *removed, not watched*, with **Watch again**. Apps you watch that aren't on this list (added with Add check → Store app, or in the checks file) are listed separately under **N other apps you watch**, with the same buttons.

**Ads and suggestions** and **AI features** are tweaks, shown and applied the same way as on Tweaks. Ads and suggestions turns off, for your account: promoted apps Windows installs on its own, web results in Start search, tips and promotions in Start, suggested content in Settings, tips, welcome screens and setup reminders, tips on the lock screen, OneDrive notices in File Explorer, search highlights, phone suggestions, the Spotlight *Learn about this picture* desktop icon, Suggested notifications, backup reminder notifications, notifications in Settings, suggested apps when sharing, and the phone panel in Start. None of them needs admin except web results in Start search, which uses a Windows policy. AI features removes Ask Copilot from right-click menus (for your account), and turns off AI in Notepad and in Paint through their policies, which need admin and apply to every account. In Paint that's Cocreator, Image Creator and Generative fill, the ones Windows lets you turn off; Paint's Copilot button stays, as do Remove background and Generative erase. Microsoft's *Turn off Microsoft consumer experiences* policy isn't offered, because Windows only honours it on Enterprise and Education. To remove Copilot itself, remove it under Preinstalled apps.

**Installed programs** lists the desktop programs that Settings > Apps lists, with their publisher, version and size, and a search box. Windows parts, updates of another program and programs that can't be removed aren't listed. **Uninstall** runs the program's own uninstaller (for a Windows Installer program, `msiexec /x` with its product code), so follow its window. A program installed for every account asks for admin; one installed for your account only runs as you. argus waits for the uninstaller and anything it starts, then checks that the program's entry is gone. If the uninstaller hands over to another program that is already running, the entry gets 2 more minutes to go. If it's still there, argus says the uninstall was cancelled or didn't finish. A program whose uninstaller isn't on the PC shows *uninstaller missing*, and argus doesn't run it; **Find leftovers** looks for what it left behind instead.

After an uninstall, argus lists what the program left behind: its install folder, firewall rules, scheduled tasks, services, Run entries and shortcuts that point inside that folder, and folders in AppData or ProgramData named exactly like the program (or *Publisher\\Program*) that no installed program claims. It only looks inside a folder that is the program's alone, never a shared one like Program Files or Common Files, or a folder another installed program is in. Drivers, tasks under *\\Microsoft\\*, and the firewall's rules for Store apps and from Group Policy are never listed. Everything found starts ticked; untick what you want to keep and press **Remove N**. After a confirm (with an admin prompt if any of it needs admin), folders and shortcuts go to the Recycle Bin, along with a Start menu folder a shortcut leaves empty. Firewall rules, scheduled tasks, services and Run entries are saved first to `%LOCALAPPDATA%\\argus\\removed\\<program>-<time>\\removed.json` (a service's settings also to a `.reg` file there). **Put back** restores the last removal, and `restore.ps1` in that folder does the same without argus. A service that Windows could only mark for deletion, because something still had it open, can be put back after a restart.

**Portable programs:** **Check** looks for programs you ran without installing them, from Downloads or a folder of their own, that left something behind. It finds them in what Windows records about programs you ran (the Program Compatibility Assistant's list, the names Windows keeps for programs that showed a window, and taskbar use), and in what firewall rules, Run entries, scheduled tasks and services point to. Programs of Windows, in Program Files, or belonging to an installed program, and folders on PATH, are left out. A program that ran only in a terminal and never showed a window isn't in Windows' records, so it's found only if something points to it. A folder of several different programs, like a downloads or installers archive, isn't taken as any one program's own folder.

Each program is listed with its folder or file, marked *gone* if its file isn't there any more or *running* if it is. **Review** shows what belongs to it, the same way as after an uninstall: the program's own file or folder (if still there), firewall rules, startup entries, tasks, services and shortcuts that point to it, and AppData or ProgramData folders named like it that no installed program claims. The program may still be one you use: untick anything you want to keep, or press **Ignore** to leave it out of the list. Remove and put back work the same way as after an uninstall. A running program can't be removed until you close it. **Ignore** leaves a program out of the list; **Show them again** brings ignored ones back.

**App updates:** **Check** asks winget which installed apps have a newer version (it goes online, so it only runs when you press it). The line says how many updates there are. Each app shows its version and the new one, with **Update**; **Update all** does them one after another. **Skip** leaves an app out, Update all included; it stays in the list marked *skipped*, with **Unskip**. Skipped apps are part of an exported setup. Updates run as you through winget, and an installer that needs admin asks Windows for it.

## System

Each section is one line: its name, a short status and its main button. Click the line to open the details; they stay open until you close the window.

- **Defender:** real-time protection, the definitions version with when Microsoft published it and when this PC installed it, last quick and full scan, and how many detections are in its history. **Quick scan** is on the line; **Full scan** and **Update definitions** are in the details. All three run as you, with no admin prompt. **Update definitions** says whether it got a newer version or already had the newest. argus reads Defender again each time you open System and after each scan or update.
- **Windows Update:** when the pause ends and how updates install (for example *notify before downloading* when set by policy), with **Open Windows Update** in the details for resuming or a shorter pause. **Pause 35 days** (or **Extend pause**, when updates are already paused) pauses Windows Update from now until 35 days from now, the longest Windows Settings offers, by writing the same pause values Windows Settings does; it needs admin, and it only appears when it would move the end of the pause later.
- **System Restore:** **Show** lists restore points in the section itself, newest first, with date and description; the section's line then says how many there are and the newest. **Create one now** saves one (Windows makes at most one a day, and says so). Both need admin, as Windows only shows restore points to administrators. **Open System Restore** opens Windows' own tool; argus doesn't restore or delete restore points.
- **Hardware:** how many hardware errors Windows logged in the last 30 days, and how many came after the last check. Each check adds new ones to Findings, so the ones since the last check appear there at the next check (or **Check now**).
- **Gaming:** Game Mode, the Xbox Game Bar controller button and hardware-accelerated GPU scheduling, each with a link to its Settings page. Windows 11 has no single switch for Game Bar itself; Game Bar's background recording is under Tweaks → Gaming.
- **Drivers:** non-Microsoft drivers with maker, version and date. The main hardware shows by default; **show all** lists software components, system devices and USB too.

**Leftover folders:** Opening System scans for folders left behind by apps you've removed: top-level folders in AppData (Roaming, Local and `Local\Programs`), ProgramData, both Program Files folders, and the dot-folders in your user folder. A folder is left out if an installed program, a driver, a service, a running app or a folder on your PATH uses it, or if it's one of Windows' own.

The line shows how many folders and their total size, with **Scan again**. The details list the five largest, each with its name and where it is; **show all** lists the rest. Check each folder before deleting it: some belong to apps that are still installed but don't register themselves. Each folder has:

- **Open** shows it in Explorer.
- **Ignore** hides it from future scans. **Ignored → Show** lists them, each with **Unignore**.
- **Delete** moves it to the Recycle Bin after a confirm. Folders outside your user folder need admin.

**Recently deleted** lists folders argus moved to the Recycle Bin, each with **Restore**, which puts it back where it was. Once you empty the Recycle Bin they can't be restored.

**Windows files** → **Repair** runs Microsoft's repair for Windows' own files, after a confirm and the admin prompt: DISM restores Windows' store of system files from Windows Update (so it needs the internet), then System File Checker replaces any damaged files. It only changes files that fail the check. It can take a while; afterwards argus says whether anything was found or repaired and whether Windows needs a restart.

**Temporary files** shows the size of your temp folder on the line and how much of it **Clean** can remove: what hasn't changed for a day. **Clean** appears when there's something to remove. The details show Windows' temp folder (its size needs admin to read) and Windows Update's downloads, with their own **Clean**. Cleaning deletes what hasn't changed for a day, so files an open app or a running installer uses stay, and files in use are skipped; the message says how much was freed. Your temp folder needs no admin. Windows' temp folder and the update downloads do, and Windows Update is stopped for a moment while its folder is emptied; Windows downloads an update again if it still needs it.

## Activity

When the PC started, shut down or restarted, went to sleep or hibernated, woke up and was signed into or out of, for the last 7 days, newest first and grouped by day. It's read from Windows' System log, which needs no admin. **Refresh** reads it again.

- **Shut down** and **Restarted** say which program asked and for which account, such as *asked by the Start menu for* your account.
- **Woke up** says how long the PC was asleep and what woke it, such as a USB controller.
- **Started after an unclean stop** (in the warning colour) means Windows didn't shut down properly before: a crash, a power cut or holding the power button.

**Unlocks and failed sign-ins** are in Windows' Security log, which only administrators can read. **Show** runs a script that only reads, after the usual confirm and Windows admin prompt, and adds unlocks and failed sign-ins (failed ones in the warning colour) to the list; each failed one says why, such as a wrong password or PIN. They stay until you close the window. When there are failed sign-ins, a line explains what they usually are, with **Open sign-in options** to change your PIN or password if one wasn't you.

## Tweaks

Windows settings that make the PC lighter or more private, in seven groups: Responsiveness, Background, Privacy, Gaming, Power, Recovery (a registry backup Windows no longer keeps by default) and Preferences (battery percentage, hidden files, Num Lock at sign-in, and keeping the hardware clock in UTC for a PC that also runs Linux). Tweaks against ads, suggestions and AI features are on the Apps page. Each group is one line saying how many of its tweaks are applied; click it to open the group. Each tweak shows what it does and whether it's **applied**, **not applied** or **partly** applied (some of its values set). Its buttons (**Apply**, **Undo**, **Watch** or **Unwatch**) are faint until you hover over it. Some tweaks take effect only after Explorer restarts, you sign in again or Windows restarts; each one says so under its name, in the confirm, and in the result after Apply or Undo.

- **Apply** shows the exact script, then runs it. Settings under `HKLM`, and Windows policies under `HKCU\Software\Policies` (which an account can read but not change), need admin; for those the confirm dialog offers to create a System Restore point first (Windows makes at most one a day, and says so in the output when it skips one).
- Before a setting is first applied, argus saves the values it's about to change, including ones that didn't exist. **Undo** puts back exactly those, deletes any key argus had to create once it's empty again. For a setting that was already applied before argus touched it, **Undo** sets each value to what a fresh Windows has instead: it deletes the values Windows doesn't have by default, such as policies, and writes the Windows default for the rest, such as 1 for a suggestion Windows shows unless told not to. The confirm shows the exact script. **Settings → Tweak backups** lists every tweak argus has saved values for, with when they were saved and what each value was. **Restore all** puts them all back, each tweak on its own so one that fails doesn't stop the rest; argus then checks each value and keeps the backup of any that didn't come back. **Export** saves them to `tweak-backups\<date>-<time>\` in the data folder as `values.reg` (double-click it, or `reg import`) and `restore.ps1`, which also puts back power plan settings. Both work without argus; values under `HKLM` need admin.
- **Watch** adds a check, so argus tells you if Windows turns the setting back. **Unwatch** removes that check and leaves the setting as it is; **Undo** removes it too.

Keys are only created when missing; existing keys and their other values are left alone.

**Turn off turbo boost on battery** (Power) changes the power plan in use instead of the registry: on battery the processor's boost mode becomes *Disabled*, so the CPU stays at its base speed; plugged in is unchanged. It goes through `powercfg` and needs no admin. **Undo** puts back the boost mode it had before (Windows' default is *Aggressive*), and **Watch** checks the plan's battery value.

## Log

**important** (the default) hides routine lines such as *argus started*. **all**, **problems**, **new** and **fixes & maintenance** filter further, and the box filters by text. Problems, including fixes and actions that failed, show in the warning colour. The same message repeated in a row shows once with a count (`×12`). Each line shows its time, what kind of line it is (such as *checked*, *changed*, *new*, *fix* or *action*, which covers scans, tweaks, cleanups and other things you started) and the message. **Open file** opens `argus.log`, where the same kinds appear as short codes (*OK*, *CHANGED*, *NEW*, *FIX*, *MAINT* and so on).

## Settings

**Appearance** shows the four themes on its line; hover one to see what it looks like, click it to switch the window's colours: **Paper** (the default, light), **Ink** (near-black with red), **Ember** (warm greys with amber) or **Harbor** (cool blue-greys). Problems inside the window show in the theme's warning colour: amber in Ember, red in the others. The tray icon stays red in every theme. Each group is one line showing its current values; click it to open it. Below it, the groups are Checks (timing, backups, your setup, presets and editing the checks file, which is only for advanced edits), Gaming, Graphics per app, Keep awake, General (notifications, Start with Windows, Show in Start menu and the Copilot key), Updates, and Credits & licences. If the tray app isn't running, a line at the top says so, with **Start it**. See [Gaming, graphics, Keep awake and the Copilot key](gaming-and-keyboard.md) for the details of those settings.

**Your setup → Export** saves your checks, which ones are muted and your settings (graphics per app included) to one `.json` file. **Import** loads such a file, on another PC or after reinstalling Windows. It shows what's in the file and asks before replacing anything, and it backs up your current checks first. What argus has learned about the PC itself, like findings and the known apps and drivers, isn't in the file. App paths in Graphics per app only work where the app is installed in the same place.
