# T6 – Manual check list: functions of daughter windows

A tab moves between native windows only with the tab menu (right-click), not with a mouse drag.

Use the build of the spec branch with the emulator or with a device that you select. Do each step in sequence. Write "pass" or "fail" and a note in the last column.

**Caution:** Do not write to a device that is in operation. Use the emulator for steps that write.

| # | Function (spec 2.1) | Step | Expected result | Result |
|---|---|---|---|---|
| 1 | State strip and title | Right-click a Plot tab and select the menu item that opens it in a new window. | The daughter shows the device state strip. Its title is "DSHub · Plot — <device> · <Profile>". | |
| 2 | Move to another window | Right-click a tab in the main window and send it to the daughter window. | The tab moves to the daughter. | |
| 3 | Move to the main window | Right-click a tab in the daughter and send it to the main window. | The tab moves to the main window. | |
| 4 | Move to a new window | Right-click a tab in the daughter and open it in a new window. | A new daughter window opens with that tab. | |
| 5 | Close returns panes | Close a daughter window with the window close button. | The window closes at once. Its panes are in the main window. | |
| 6 | Last pane moves away | Send the last tab of a daughter to the main window with the tab menu. | The empty daughter closes. | |
| 7 | Geometry is saved | Move and resize a daughter. Close DSHub and start it again. | The daughter opens at the same position and size. | |
| 8 | Monitor that is gone | (Only with two monitors.) Put a daughter on the second monitor. Close DSHub. Disconnect the monitor. Start DSHub. | The daughter opens next to the main window. | |
| 9 | Confirmation dialog | In a daughter, start a command that asks for confirmation. | The dialog shows in each window. Cancel closes it in all windows. | |
| 10 | Keyboard: `/` | Click an empty area of the daughter. Push `/`. | The first search field in the daughter gets the focus. | |
| 11 | Keyboard: Ctrl+S | Change a dashboard in a daughter. Click the main window. Push Ctrl+S. | The dashboard change in the daughter is saved. | |
| 12 | Command palette | Push Ctrl+K in the main window. Select a pane. | The pane opens. | |
| 13 | Toasts | Do an action that shows a toast (for example a write with no Control). | The toast shows in the main window, as before. | |
| 14 | Plot screenshot | In a daughter Plot, use the screenshot function. | The image file contains the daughter Plot. | |
| 15 | Add to Plot | In a register table in a daughter, use "Add to Plot". | The trace is added to the Plot (or a new Plot opens). | |
| 16 | Autosave, idle | Do not touch DSHub for 30 s, with no device connected. | DSHub writes no settings file (the file time does not change). | |
| 17 | Hold and zoom per window | Put a Plot in the main window and one in a daughter. Hold and zoom the daughter Plot. | The main Plot does not change. | |
| 18 | Main window hidden | Move the main window to a workspace that is not shown. Watch the daughter Plot for 30 s. | The daughter Plot moves with live data. | |
| 19 | Main window shown again | Show the main window again. | The main Plot has no gap. | |
| 20 | Close while main hidden | With the main window hidden, close the daughter. Show the main window. | The daughter closed at once. Its panes are in the main window. | |

Approved by the user: ____ (date)
