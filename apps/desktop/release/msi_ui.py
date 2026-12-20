"""Add native Windows Installer dialogs to a freshly built wixl database."""
import subprocess
import sys
import tempfile
from pathlib import Path


def install_ui(msi):
    def export(table):
        return subprocess.check_output(["msiinfo", "export", msi, table]).decode().splitlines()

    def write(table, columns, types, keys, rows):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp, table + ".idt")
            lines = [columns.split(), types.split(), [table, *keys.split()], *rows]
            path.write_bytes("".join("\t".join(map(str, row)) + "\r\n" for row in lines).encode())
            subprocess.run(["msibuild", msi, "-i", path], check=True)

    def append(table, rows):
        header, types, keys, *old = export(table)
        write(table, header, types, keys.split("\t", 1)[1],
              [line.split("\t") for line in old] + rows)

    dialogs, controls, events = [], [], []

    def dialog(name, first, default, cancel, title, description):
        dialogs.append([name, 50, 50, 360, 228, 3, "Rikka Setup", first, default, cancel])
        control("Title", "Text", 18, 14, 324, 22, "{\\TitleFont}" + title)
        control("Info", "Text", 18, 40, 324, 28, description)
        control("Separator", "Line", 0, 186, 360, 1)

    def control(name, kind, x, y, w, h, label="", next_id="", prop="", flags=3):
        controls.append([dialogs[-1][0], name, kind, x, y, w, h, flags, prop, label, next_id, ""])

    def button(name, x, label, next_id, *actions):
        control(name, "PushButton", x, 196, 76, 20, label, next_id)
        for index, (event, value) in enumerate(actions, 1):
            events.append([dialogs[-1][0], name, event, value, "1", index])

    dialog("Location", "Path", "Next", "Cancel", "Install Rikka",
           "Share one mouse and keyboard across computers. Choose a folder you can write to with your Windows account.")
    control("Label", "Text", 18, 82, 320, 14, "Installation folder")
    control("Path", "PathEdit", 18, 100, 241, 19, "", "Browse", "INSTALLDIR")
    control("Hint", "Text", 18, 130, 324, 30, "Setup will add Rikka to your Start menu. You can configure launch at login when you first open Rikka.")
    control("Browse", "PushButton", 266, 100, 76, 19, "Browse...", "Next")
    events.append(["Location", "Browse", "SpawnDialog", "Folders", "1", 1])
    button("Next", 184, "Next >", "Cancel", ("SetTargetPath", "INSTALLDIR"), ("NewDialog", "Confirm"))
    button("Cancel", 266, "Cancel", "Path", ("EndDialog", "Exit"))

    dialog("Folders", "Drive", "Choose", "Cancel", "Choose a folder",
           "Select a drive and open a folder, or type a new folder name.")
    control("Drive", "DirectoryCombo", 18, 62, 248, 70, "", "Up", "INSTALLDIR", 3 + 0x20000)
    control("Up", "PushButton", 272, 62, 70, 18, "Up", "List")
    events.append(["Folders", "Up", "DirectoryListUp", "0", "1", 1])
    control("List", "DirectoryList", 18, 84, 324, 68, "", "Path", "INSTALLDIR")
    control("Path", "PathEdit", 18, 158, 324, 18, "", "Choose", "INSTALLDIR")
    button("Choose", 184, "Select", "Cancel", ("SetTargetPath", "INSTALLDIR"), ("EndDialog", "Return"))
    button("Cancel", 266, "Cancel", "Drive", ("Reset", "0"), ("EndDialog", "Return"))

    dialog("Confirm", "Install", "Install", "Cancel", "Ready to install",
           "Rikka will be installed for the current Windows account in this folder.")
    control("Destination", "Text", 18, 78, 324, 80, "[INSTALLDIR]")
    button("Back", 102, "< Back", "Install", ("NewDialog", "Location"))
    button("Install", 184, "Install", "Cancel", ("EndDialog", "Return"))
    button("Cancel", 266, "Cancel", "Back", ("EndDialog", "Exit"))

    dialog("Complete", "Open", "Open", "Close", "Rikka is installed",
           "Open Rikka to set up your keyboard, mouse and startup preferences, then pair your computers.")
    button("Open", 184, "Open Rikka", "Close", ("DoAction", "LaunchRikka"), ("EndDialog", "Return"))
    button("Close", 266, "Close", "Open", ("EndDialog", "Return"))

    write("Dialog", "Dialog HCentering VCentering Width Height Attributes Title Control_First Control_Default Control_Cancel",
          "s72 i2 i2 i2 i2 I4 L128 s50 S50 S50", "Dialog", dialogs)
    write("Control", "Dialog_ Control Type X Y Width Height Attributes Property Text Control_Next Help",
          "s72 s50 s20 i2 i2 i2 i2 I4 S50 L0 S50 L50", "Dialog_ Control", controls)
    write("ControlEvent", "Dialog_ Control_ Event Argument Condition Ordering",
          "s72 s50 s50 L255 S255 I2", "Dialog_ Control_ Event Argument Condition", events)
    write("TextStyle", "TextStyle FaceName Size Color StyleBits", "s72 l32 i2 I4 I2", "TextStyle",
          [["BodyFont", "Segoe UI", 9, "", ""], ["TitleFont", "Segoe UI", 14, "", 1]])
    # Keep removal inside the installation transaction so an install
    # failure can roll back the previous product as well.
    subprocess.run(["msibuild", msi, "-q",
                    "UPDATE `InstallExecuteSequence` SET `Sequence` = 1501 WHERE `Action` = 'RemoveExistingProducts'"],
                   check=True)
    append("Property", [["DefaultUIFont", "BodyFont"]])
    append("CustomAction", [["LaunchRikka", 210, "RikkaExe", "", ""]])
    append("InstallUISequence", [["Location", "NOT Installed AND UILevel = 5", 1250],
                                 ["Complete", "NOT Installed AND UILevel = 5", -1]])


if __name__ == "__main__":
    install_ui(sys.argv[1])
