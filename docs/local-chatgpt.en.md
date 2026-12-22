# Use the ChatGPT app on your Mac

[简体中文](local-chatgpt.md) · [Change Tracker](agents.en.md)

This feature is available in the **Sampan Inline** macOS desktop preview. Its settings, caches and reviews are separate from the 0.0.1 release.

1. Select your conversation in `/Applications/ChatGPT.app`. Keep both windows on the same desktop and out of macOS full screen. If ChatGPT is closed, Sampan tries to launch it. ChatGPT decides which conversation opens.
2. In Sampan Inline, open the folder where the desktop app writes files. If it uses a separate Git worktree, open that worktree. Choose **Change Tracker → Use ChatGPT on This Mac**. Tracking saves pending editor changes before taking the initial snapshot.
3. If prompted, click **Request Accessibility Access**. In **System Settings → Privacy & Security → Accessibility**, enable Sampan Inline, then return and click **Try Again**. Restart the app if macOS requests it. To position the windows yourself without granting access, choose **Use Sidebar Only**.
4. Work in ChatGPT on the left. The column on the right shows files and changes saved to disk. Click a changed file to review the diff. Switch to Sampan with ⌘Tab or choose **Back to IDE** or **Expand IDE** to fill the available desktop. Use **ChatGPT** in the title bar to return to the app with the same review in progress.
5. Choose **Restore Window** to recover Sampan’s previous size and position. Stop tracking in **Change Tracker** when finished. ChatGPT stays open.

## How the windows work together

ChatGPT owns its window, conversation, sign-in and input. Sampan uses macOS Accessibility to position the window and transfer focus. The two apps keep separate processes and appear separately in the app switcher. Sampan does not read conversations, credentials or window pixels, nor does it send the project path or conversation commands to ChatGPT.

Sampan tries to restore the original window bounds when you return. If you move, resize or minimize the window yourself, Sampan yields control. macOS may constrain the window to fit the screen. After a Space, full-screen or display change, bring both windows to the same desktop and reconnect. Use the sidebar alone on small screens.

The tracker sees all local saves in the selected folder, including your own. Changes in another worktree or a remote sandbox only appear after reaching that folder. Pairing windows grants no file access to ChatGPT.
