//! Test only on a fresh Windows CI account, never on a developer's clipboard.
#![cfg(windows)]

use rune::clipboard::{ClipboardOffer, clipboard_read_format, clipboard_write_formats};
use std::process::Command;

#[test]
#[ignore = "uses the disposable Windows runner's clipboard"]
fn system_clipboard_exchanges_unicode_with_powershell() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let from_rune = "Пуск · ST-001 — ΔР, МПа";
    let to_rune = "Проверка · Ω — РУГ";
    clipboard_write_formats(ClipboardOffer::new().text(from_rune)).unwrap();
    // Have another process verify CF_UNICODETEXT and replace it. Never print
    // clipboard contents to CI logs even on failure.
    let status = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-STA",
            "-Command",
            r#"$ErrorActionPreference='Stop'
           Add-Type -AssemblyName System.Windows.Forms
           if ([Windows.Forms.Clipboard]::GetText() -cne $env:RDGEN_OUT) {exit 2}
           [Windows.Forms.Clipboard]::SetText($env:RDGEN_IN)"#,
        ])
        .env("RDGEN_OUT", from_rune)
        .env("RDGEN_IN", to_rune)
        .status()
        .unwrap();
    assert!(status.success());
    assert!(clipboard_read_format("text/plain").as_deref() == Some(to_rune.as_bytes()));
}
