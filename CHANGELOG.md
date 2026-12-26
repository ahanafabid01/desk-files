# Changelog

## 1.2.1

- Drag selection: draw a box from the empty part of any line, not only from below the list. Shift adds to the selection, Ctrl turns it around,
  and the list scrolls at the edges. Dragging a name still takes the file along.
- Quick access: the sidebar shows the folders pinned in Windows. "Pin to Quick access" and "Unpin from Quick access" are in the right-click
  menu and in the ⋯ menu, and change the same list File Explorer uses.
- The line under the mouse is clearly marked, in the sidebar too, and a click selects at once.
- Fixed: after scrolling to the end of a long folder, a shorter one could look empty or start halfway down the window.
- Fixed: places opened earlier stayed marked in the sidebar.

## 1.2.0

- The Open, Save and Select folder windows inside other programs are Desk Files too, for example when you attach a file in a browser or open a
  folder in VS Code. The program gets your choice as before, and Windows still asks before replacing a file.
- "Use the window from Windows this time" in the ⋯ menu brings back the other window.
- Fixed: a horizontal scroll bar with nothing to scroll could stay in the list.

## 1.1.0

- Takes the place of File Explorer everywhere: also for "Show in folder" in browsers and other programs, with the file selected, and for
  programs that start File Explorer themselves.
- Copying and moving many files is much faster: 1,500 small files in about 1 second, where File Explorer's own copying took 8 to 15.
- "Extract here" for zip, 7z, rar and tar files, also much faster: 1,500 files in about 2 seconds instead of 11 to 16.
- Search box: the whole box can be clicked, Ctrl+Backspace removes a word, and the cursor stays in it when you switch windows.
- Fixed: with File Explorer replaced, "Show in folder" could keep the other program waiting for 20 seconds.

## 1.0.0

First version.

- Tabs, address bar, search, sidebar with drives, details and picture views, and the full Windows right-click menu.
- Copy, move, rename, delete to the Recycle Bin and drag and drop, all done by Windows itself.
- Can open folders and Win+E instead of File Explorer, and gives both back when you turn it off or uninstall.
- Installer and uninstaller, plus a portable version.
