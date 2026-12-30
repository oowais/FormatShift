## Installing

**Windows:** download **both** the `Setup.exe` and the `.nupkg` file from
Assets below **into the same folder**, then run the `Setup.exe`. It
installs per-user (no admin prompt) to `%LocalAppData%\FormatShift` and
launches the app. The `.nupkg` must stay next to the `Setup.exe` — it is
required for installation and for future built-in updates (issue #12).

**Linux:** download the `.AppImage`, make it executable
(`chmod +x FormatShift-*.AppImage`), and run it.

Everything runs fully offline — FFmpeg and the AI upscaler are bundled.
Installers are currently **unsigned**, so SmartScreen may warn on Windows
(More info → Run anyway); code signing is planned.
