"""Add branded native Windows Installer dialogs and bitmaps to a wixl database."""
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

ASSETS = Path(__file__).resolve().parent / "assets"


def _solid_bmp(width: int, height: int, rgb: tuple[int, int, int]) -> bytes:
    """Minimal valid 24-bit BMP fallback when macOS sips is unavailable."""
    r, g, b = rgb
    row = bytes([b, g, r]) * width
    pad = (4 - (len(row) % 4)) % 4
    pixel_data = (row + b"\x00" * pad) * height
    file_size = 54 + len(pixel_data)
    header = struct.pack("<2sIHHI", b"BM", file_size, 0, 0, 54)
    dib = struct.pack("<IIIHHIIIIII", 40, width, height, 1, 24, 0, len(pixel_data), 2835, 2835, 0, 0)
    return header + dib + pixel_data


def _render_bmp(svg_name: str, out_path: Path, width: int, height: int, fallback_rgb: tuple[int, int, int]):
    svg = ASSETS / svg_name
    if svg.is_file() and shutil.which("sips"):
        png = out_path.with_suffix(".png")
        r1 = subprocess.run(["sips", "-s", "format", "png", str(svg), "--out", str(png)],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if r1.returncode == 0 and png.is_file():
            r2 = subprocess.run(["sips", "-s", "format", "bmp", "-z", str(height), str(width),
                                 str(png), "--out", str(out_path)],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            png.unlink(missing_ok=True)
            if r2.returncode == 0 and out_path.is_file():
                return
    out_path.write_bytes(_solid_bmp(width, height, fallback_rgb))


def install_ui(msi, *, stable=False):
    def export(table):
        return subprocess.check_output(["msiinfo", "export", msi, table]).decode().splitlines()

    def write(table, columns, types, keys, rows):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp, table + ".idt")
            lines = [columns.split(), types.split(), [table, *keys.split()], *rows]
            path.write_bytes("".join("\t".join(map(str, row)) + "\r\n" for row in lines).encode("ascii"))
            subprocess.run(["msibuild", msi, "-i", path], check=True)

    def append(table, rows):
        header, types, keys, *old = export(table)
        write(table, header, types, keys.split("\t", 1)[1],
              [line.split("\t") for line in old] + rows)

    # wixl emits a detect-only Upgrade row for newer installations. Only
    # Stable packages can replace them, with explicit worker opt-in. This
    # property is an installer UX guard, not an authentication mechanism.
    if stable:
        def replace_row(table, match, column, change):
            header, types, keys, *data = export(table)
            rows = [line.split("\t") for line in data]
            row, = [r for r in rows if match(r)]
            row[column] = change(row[column])
            write(table, header, types, keys.split("\t", 1)[1], rows)

        replace_row("Upgrade", lambda r: r[-1] == "WIX_DOWNGRADE_DETECTED" and r[4] == "2",
                    4, lambda _: "1")
        replace_row("LaunchCondition", lambda r: r[0] == "NOT WIX_DOWNGRADE_DETECTED",
                    0, lambda condition: condition + ' OR RIKKA_RETURN_STABLE = "1"')
        replace_row("Property", lambda r: r[0] == "SecureCustomProperties",
                    1, lambda properties: properties + ";RIKKA_RETURN_STABLE")

    # Embed branded 24-bit BMP assets into the MSI Binary table.
    with tempfile.TemporaryDirectory() as tmp:
        bin_dir = Path(tmp, "Binary")
        bin_dir.mkdir()
        dialog_bmp = bin_dir / "DialogBmp.bmp"
        banner_bmp = bin_dir / "BannerBmp.bmp"
        _render_bmp("msi-dialog.svg", dialog_bmp, 493, 312, (245, 245, 247))
        _render_bmp("msi-banner.svg", banner_bmp, 493, 58, (245, 245, 247))
        idt = Path(tmp, "Binary.idt")
        lines = [
            ["Name", "Data"],
            ["s72", "v0"],
            ["Binary", "Name"],
            ["DialogBmp", "DialogBmp.bmp"],
            ["BannerBmp", "BannerBmp.bmp"],
        ]
        idt.write_bytes("".join("\t".join(row) + "\r\n" for row in lines).encode())
        subprocess.run(["msibuild", str(Path(msi).resolve()), "-i", str(idt)], cwd=tmp, check=True)

    dialogs, controls, events = [], [], []

    def control(name, kind, x, y, w, h, label="", next_id="", prop="", flags=3):
        controls.append([dialogs[-1][0], name, kind, x, y, w, h, flags, prop, label, next_id, ""])

    def button(name, x, label, next_id, *actions):
        control(name, "PushButton", x, 243, 66, 18, label, next_id)
        for index, (event, value) in enumerate(actions, 1):
            events.append([dialogs[-1][0], name, event, value, "1", index])

    def hero_dialog(name, first, default, cancel, title, description):
        dialogs.append([name, 50, 50, 370, 270, 3, "Rikka Setup", first, default, cancel])
        control("Backdrop", "Bitmap", 0, 0, 370, 234, "DialogBmp", flags=1)
        control("Title", "Text", 135, 22, 220, 28, "{\\TitleFont}" + title, flags=0x10003)
        control("Info", "Text", 135, 56, 220, 44, "{\\BodyFont}" + description, flags=0x10003)
        control("Separator", "Line", 0, 234, 370, 1)

    def banner_dialog(name, first, default, cancel, title, description):
        dialogs.append([name, 50, 50, 370, 270, 3, "Rikka Setup", first, default, cancel])
        control("Banner", "Bitmap", 0, 0, 370, 44, "BannerBmp", flags=1)
        control("Title", "Text", 16, 7, 290, 16, "{\\BannerTitleFont}" + title, flags=0x10003)
        control("Info", "Text", 16, 23, 290, 18, "{\\MutedFont}" + description, flags=0x10003)
        control("BannerLine", "Line", 0, 44, 370, 1)
        control("Separator", "Line", 0, 234, 370, 1)

    # 1. Branded Welcome page
    hero_dialog("Welcome", "Next", "Next", "Cancel", "Welcome to Rikka",
                "Control your Mac, Windows, and Linux computers seamlessly with one mouse and keyboard.")
    control("Bullet1", "Text", 135, 110, 10, 20, "{\\AccentFont}>", flags=0x10003)
    control("Feature1", "Text", 147, 110, 208, 20, "{\\BodyFont}Low-latency LAN mouse & keyboard sharing", flags=0x10003)
    control("Bullet2", "Text", 135, 132, 10, 20, "{\\AccentFont}>", flags=0x10003)
    control("Feature2", "Text", 147, 132, 208, 20, "{\\BodyFont}2D drag-and-drop multi-display layout", flags=0x10003)
    control("Bullet3", "Text", 135, 154, 10, 20, "{\\AccentFont}>", flags=0x10003)
    control("Feature3", "Text", 147, 154, 208, 20, "{\\BodyFont}Instant clipboard & file transfer", flags=0x10003)
    control("ScopeNote", "Text", 135, 196, 220, 26, "{\\MutedFont}Installs for your current Windows account without administrator privileges.", flags=0x10003)
    button("Next", 220, "Next >", "Cancel", ("NewDialog", "Location"))
    button("Cancel", 292, "Cancel", "Next", ("EndDialog", "Exit"))

    # 2. Install location
    banner_dialog("Location", "Path", "Next", "Cancel", "Choose Install Location",
                  "Select the folder where Rikka should be installed.")
    control("Label", "Text", 20, 66, 330, 14, "Installation folder")
    control("Path", "PathEdit", 20, 84, 252, 19, "", "Browse", "INSTALLDIR")
    control("Browse", "PushButton", 278, 84, 72, 19, "Browse...", "Back")
    control("Hint", "Text", 20, 118, 330, 42,
            "{\\MutedFont}Rikka will be added to your Start menu. You can configure launch at login and pair nearby computers when you first open Rikka.")
    events.append(["Location", "Browse", "SpawnDialog", "Folders", "1", 1])
    button("Back", 148, "< Back", "Next", ("NewDialog", "Welcome"))
    button("Next", 220, "Next >", "Cancel", ("SetTargetPath", "INSTALLDIR"), ("NewDialog", "Confirm"))
    button("Cancel", 292, "Cancel", "Path", ("EndDialog", "Exit"))

    # 3. Folder picker
    banner_dialog("Folders", "Drive", "Choose", "Cancel", "Change Destination Folder",
                  "Browse to the destination folder.")
    control("Drive", "DirectoryCombo", 20, 58, 252, 70, "", "Up", "INSTALLDIR", 3 + 0x20000)
    control("Up", "PushButton", 278, 58, 72, 18, "Up", "List")
    events.append(["Folders", "Up", "DirectoryListUp", "0", "1", 1])
    control("List", "DirectoryList", 20, 82, 330, 108, "", "Path", "INSTALLDIR")
    control("Path", "PathEdit", 20, 198, 330, 18, "", "Choose", "INSTALLDIR")
    button("Choose", 220, "Select", "Cancel", ("SetTargetPath", "INSTALLDIR"), ("EndDialog", "Return"))
    button("Cancel", 292, "Cancel", "Drive", ("Reset", "0"), ("EndDialog", "Return"))

    # 4. Ready to install
    banner_dialog("Confirm", "Install", "Install", "Cancel", "Ready to Install Rikka",
                  "Review your installation folder, then click Install to begin.")
    control("DestLabel", "Text", 20, 68, 330, 14, "{\\MutedFont}Destination folder:")
    control("Destination", "Text", 20, 86, 330, 44, "[INSTALLDIR]")
    control("ReadyHint", "Text", 20, 142, 330, 40,
            "{\\MutedFont}Setup will install Rikka for your current Windows account and create a Start menu shortcut.")
    button("Back", 148, "< Back", "Install", ("NewDialog", "Location"))
    button("Install", 220, "Install", "Cancel", ("EndDialog", "Return"))
    button("Cancel", 292, "Cancel", "Back", ("EndDialog", "Exit"))

    # 5. Branded Complete page
    hero_dialog("Complete", "Open", "Open", "Close", "Rikka is ready",
                "Installation is complete. Open Rikka to arrange your screens and pair nearby computers.")
    control("CompleteHint", "Text", 135, 114, 220, 40,
            "{\\MutedFont}Rikka will stay handy in your system tray so you can pause or switch layouts anytime.", flags=0x10003)
    button("Open", 220, "Open Rikka", "Close", ("DoAction", "LaunchRikka"), ("EndDialog", "Return"))
    button("Close", 292, "Close", "Open", ("EndDialog", "Return"))

    write("Dialog", "Dialog HCentering VCentering Width Height Attributes Title Control_First Control_Default Control_Cancel",
          "s72 i2 i2 i2 i2 I4 L128 s50 S50 S50", "Dialog", dialogs)
    write("Control", "Dialog_ Control Type X Y Width Height Attributes Property Text Control_Next Help",
          "s72 s50 s20 i2 i2 i2 i2 I4 S50 L0 S50 L50", "Dialog_ Control", controls)
    write("ControlEvent", "Dialog_ Control_ Event Argument Condition Ordering",
          "s72 s50 s50 L255 S255 I2", "Dialog_ Control_ Event Argument Condition", events)
    # MSI TextStyle Color is 0x00BBGGRR: #1D1D1F -> 2039069, #6E6E73 -> 7564910, #0067C0 -> 12609280.
    write("TextStyle", "TextStyle FaceName Size Color StyleBits", "s72 l32 i2 I4 I2", "TextStyle", [
        ["BodyFont", "Segoe UI", 9, 2039069, ""],
        ["MutedFont", "Segoe UI", 9, 7564910, ""],
        ["TitleFont", "Segoe UI", 14, 2039069, 1],
        ["BannerTitleFont", "Segoe UI", 11, 2039069, 1],
        ["AccentFont", "Segoe UI", 9, 12609280, 1],
    ])
    # Keep removal inside the installation transaction so an install
    # failure can roll back the previous product as well.
    subprocess.run(["msibuild", msi, "-q",
                    "UPDATE `InstallExecuteSequence` SET `Sequence` = 1501 WHERE `Action` = 'RemoveExistingProducts'"],
                   check=True)
    append("Property", [["DefaultUIFont", "BodyFont"]])
    append("CustomAction", [["LaunchRikka", 210, "RikkaExe", "", ""]])
    append("InstallUISequence", [["Welcome", "NOT Installed AND UILevel = 5", 1250],
                                 ["Complete", "NOT Installed AND UILevel = 5", -1]])


if __name__ == "__main__":
    install_ui(sys.argv[1], stable=sys.argv[2:] == ["--stable"])
