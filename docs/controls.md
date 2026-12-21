# Keyboard, mouse and controllers

## Native PC controls

The Six share package starts with `native_kbm = on` and `prompts = auto`. Native mode maps keys and mouse buttons to the game's own actions. On-screen prompts follow the active input.

1. Open **Settings → Controls → Key bindings** in the launcher. Check **Native PC Keyboard & Mouse**. A mode switch takes effect on the next start.
2. Choose a preset or edit the primary and secondary slots for an action. Use the keyboard view to see which actions share a key and review the conflicts before changing it.
3. For look sensitivity and inverted Y, use **Pause → Settings → Controls → Keyboard & Mouse** in the game. **F10** opens the runtime's control and binding tabs.

In the portable layout the launcher stores the native map in `keymappings.xml` beside `vodka.exe`. It keeps up to ten previous maps in `backups/keymaps/`. Back up a custom map before switching builds.

## Controller emulation

Turning off native PC input switches keyboard and mouse controls to the `bindings.ini` mapping. The shortcuts below describe that mapping. Native presets and custom keymaps can assign different actions.

Use **F10 → Controls** for aim sensitivity, driving, **Extra PC keys** and **Button icons**. Open **F10 → Key bindings** to remap an action. Select its key, then press a new key or mouse button. Esc cancels and Delete clears the binding.

Extra PC keys include **H** for headlights, **G** for quick throw or detonation, **X** to switch shoulders, **Ctrl** to dive and the right mouse button to aim from a vehicle without braking. Controls are adapted from `CNF-Mouse-Keyboard`, `Night6767/NativeKeyboardandMouse`, `Darner` and `larpcity/larp` (GPL-3.0-or-later).

Keep your current controller scheme. With the default keyboard bindings, use **Shift** to run, **Space** to jump or use the handbrake, **Ctrl** to crouch or lean, **N** for the horn, and **Enter** to confirm menus. For automatic repeated taps, bind **Shift** to **Auto-sprint** under **F10 → Key bindings** and choose **Tap** under **F10 → Controls → Sprint input**.

**Partial trigger pressure** — For a minigame that needs a steady trigger, hold **U** for LT or **O** for RT. Each starts at 50%. For a single-trigger prompt, a vehicle interaction, or a minigame that doesn't detect these keys, hold **Alt** as well (the default **RightStickMouse** modifier).

| Hold | Decrease | Increase |
| --- | --- | --- |
| **U** for LT | **7** | **8** |
| **O** for RT | **9** | **0** |

Use the top row of number keys. Release the number to keep that pressure, then release **U** or **O** to let go of the trigger. You can hold both triggers at different levels. For example, to steady engine RPM, hold **Alt + O**, tap **9** or **0** until the gauge is in range, then keep holding **Alt + O**. Existing key assignments take priority. In detected two-trigger minigames, the mouse buttons also raise pressure gradually while held and lower it on release.

With **Keyboard vehicle controls** on, pilots use **W/S** for throttle, **Shift/Ctrl** for pitch, **Q/E** for yaw and **G** for landing gear. Throttle follows the forward and back bindings. Choose two non-conflicting pitch keys under **F10 → Key bindings → Aircraft** or **Vehicles and aircraft** in the launcher to keep those keys on throttle. If either direction has no usable key, forward and back control pitch instead.

**Other shortcuts** · `F5` temporarily use on-foot controls · `F6` lock or unlock the cursor · `F7` switch views · `F8` cycle vehicle camera auto-center · `[` / `]` adjust aim sensitivity · `Alt+Enter` toggle borderless fullscreen.

## DualSense and other controllers

Connect a DualSense over USB for speaker audio and detailed haptics. In **Settings → Controls**, check **Adaptive triggers**, **Haptic feedback** and **Light bar**. To mute feedback, set **Vibration & Haptics Strength** to **0** in the game's controller settings.

With multiple controllers connected, Auto checks for duplicate input from remapping software. This can delay PlayStation buttons and triggers by about 16 ms. Two simultaneous button presses on different controllers can look like a duplicate.

If a PlayStation controller does not respond, install **SDL3** under **System → Runtimes** and choose **SDL** under **Settings → Controls → PlayStation controller input**. Restart the game. **Native** gives the controller priority and pauses other controllers while it reports input. **Auto** respects your existing environment overrides. Switching input modes keeps your saved trigger and vibration preferences.

If the mouse pointer stays visible while you use a controller, try setting `LARP_HIDE_PAD_CURSOR=1`. You can also edit `bindings.ini` during play. The game reloads saved changes automatically.

See [in-game settings](configuration.md#in-game-settings) for the overlay, menu scale and performance alerts.

[Back to Six VODKA](../README.md)
