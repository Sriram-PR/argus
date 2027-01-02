# Gaming, graphics, Keep awake and the Copilot key

These all run in the **tray app**, so they only work while it's running.

## Postponing checks during games

Windows reports when a full-screen app, a full-screen Direct3D game or presentation mode is active. While it does, a due check waits 10 minutes at a time, so starting PowerShell can't cause a hitch mid-game. Turn it off in **Settings → Gaming**.

## Game warnings

Every 5 seconds the tray app checks whether a full-screen game has just started. If one has, it warns you when:

- **the PC is on battery**, or
- **a VPN is connected**: a network adapter that's up and whose name or description contains one of the words in **Settings → Gaming → VPN adapter words** (default `vpn, wireguard`, which catches Proton VPN's "ProtonVPN / WireGuard Tunnel").

Windows holds notifications back while a game is full screen, so each warning also plays the system alert sound, which isn't held. Each warning shows at most once every 30 minutes, so alt-tabbing doesn't repeat it.

## Graphics per app

**Settings → Graphics per app** lists the apps you select, under **Selected apps**. Each is set to **By power source**, using the discrete GPU when the PC is plugged in and the integrated GPU on battery, **Always discrete**, for a game you want on the discrete GPU even on battery, or **Always integrated**, for an app that never needs the discrete GPU. **Choose app** lists the apps in your Start menu, with a filter; **Browse for another app** picks any other exe. **Remove** hands an app back to Windows' own choice.

This needs two graphics chips, a power-saving one and a high-performance one, as most gaming laptops have. argus asks Windows which chip it uses for each. On a PC where the same chip does both, the section says so, **Choose app** is greyed out (hover it for why), and Home shows the chip's name instead of which chip is in use.

argus sets the same per-app choice as Settings → System → Display → Graphics, under `HKCU\Software\Microsoft\DirectX\UserGpuPreferences`, and leaves any other options stored there (such as Auto HDR) alone. argus switches the moment Windows reports the change. Windows applies the choice when an app starts, so an app that's already open keeps its GPU until you close and reopen it; if an app set by power source is open when you plug in or unplug, one notification says so.

Some apps, Discord among them, install each version in its own `app-x.y.z` folder, and Windows keeps the choice per exe path. For those, argus covers every version folder and checks again every minute, so an update doesn't undo it.

## Keep awake

From the tray menu or **Settings → Keep awake**: keep the PC awake until you turn it off, or for 30 minutes, 1, 2 or 4 hours, and optionally keep the screen on too. argus asks Windows not to sleep while it runs (the same mechanism as PowerToys Awake) and doesn't change any power settings. `powercfg /requests`, run as admin, lists argus under SYSTEM (and DISPLAY with the screen on) while it's active.

## Copilot key as Right Ctrl

Some laptops have a Copilot key instead of a Right Ctrl. That key sends Win+Shift+F23. With **Settings → General → Copilot key as Right Ctrl** on, the tray app watches for F23. While the key is held, it releases the Win and Shift the key pressed and holds Right Ctrl instead. It ignores the Win and Shift releases the key sends at the end, so Start doesn't open and nothing stays held. Every other key passes through untouched.

### Finding out what a key sends

```
argus.exe --keytest
```

For 20 seconds this writes every key event (virtual-key code, scan code, up or down, injected or not) to `keytest.log` in the data folder, without opening a window. Don't type anything private while it runs.
