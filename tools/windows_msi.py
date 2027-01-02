"""WiX 5 per-user MSI. Package only known player files, never a portable profile."""

from pathlib import Path
import os
import subprocess
import uuid
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
WXS = ROOT / "packaging/windows/aurestia.wxs"
NS = "{http://wixtoolset.org/schemas/v4/wxs}"
UPGRADE_CODE = uuid.UUID("4E63999E-F179-4BB7-9E48-E30FF4F1E9C2")
SIGNATURE = bytes.fromhex("D0CF11E0A1B11AE1")


def product_code(version):
    return "{" + str(uuid.uuid5(UPGRADE_CODE, version)).upper() + "}"


def check_setup(path):
    with path.open("rb") as stream:
        if stream.read(8) != SIGNATURE:
            raise ValueError("Invalid Windows Installer package")


def write_source(stage, output):
    tree = ET.parse(WXS)
    package = tree.find(NS + "Package")
    if uuid.UUID(package.get("UpgradeCode")) != UPGRADE_CODE:
        raise ValueError("Inconsistent installer upgrade identity")
    group = package.find(NS + "ComponentGroup")
    directory = package.find(f".//{NS}Directory[@Id='INSTALLFOLDER']")
    player = group.find(NS + "Component")
    ET.SubElement(player, NS + "RemoveFolder", Id="RemovePrograms", Directory="Programs", On="uninstall")
    ET.SubElement(player, NS + "RemoveFolder", Id="RemovePlayer", On="uninstall")
    for name in ("LICENSE", "NOTICE.md", "aurestia.svg", "aurestia.updates"):
        ET.SubElement(player, NS + "File", Source=str(stage / name))

    def notices(path, parent):
        relative = path.relative_to(stage).as_posix()
        guid = uuid.uuid5(UPGRADE_CODE, relative)
        node = ET.SubElement(parent, NS + "Directory", Id="Dir" + guid.hex, Name=path.name)
        component = ET.SubElement(group, NS + "Component", Id="Group" + guid.hex,
                                  Directory=node.get("Id"), Guid=str(guid))
        ET.SubElement(component, NS + "RegistryValue", Root="HKCU", Key=r"Software\E31n\Aurestia\Installer",
                      Name=relative, Type="string", Value="[ProductVersion]", KeyPath="yes")
        ET.SubElement(component, NS + "RemoveFolder", Id="Remove" + guid.hex, On="uninstall")
        for file in sorted(path.iterdir()):
            if file.is_symlink():
                raise ValueError("Unexpected link in notices")
            if file.is_dir():
                notices(file, node)
            else:
                file_id = uuid.uuid5(UPGRADE_CODE, file.relative_to(stage).as_posix())
                ET.SubElement(component, NS + "File", Id="File" + file_id.hex, Source=str(file))

    notices(stage / "notices", directory)
    ET.register_namespace("", NS[1:-1])
    ET.register_namespace("ui", NS[1:-1] + "/ui")
    tree.write(output, encoding="utf-8", xml_declaration=True)


def build(stage, archive, version):
    stage = stage.resolve()
    source = stage.parent / "installer.wxs"
    write_source(stage, source)
    wix = ["dotnet", os.environ["WIX_DLL"]] if os.environ.get("WIX_DLL") else ["wix"]
    subprocess.run([*wix, "build", "-arch", "x64", "-pdbtype", "none", "-ext", "WixToolset.UI.wixext",
                    "-d", f"AppVersion={version}", "-d", f"InputDir={stage}",
                    "-d", f"ProductCode={product_code(version)}",
                    "-d", f"ArtDir={WXS.parent}",
                    "-d", f"AppIcon={ROOT / 'assets/brand/aurestia.ico'}",
                    "-o", str(archive.resolve()), str(source)], check=True)
    check_setup(archive)
    # ICE91 flags profile folders in packages which may also install per-machine.
    # This installer is per-user only. Keep all other Windows Installer checks on.
    subprocess.run([*wix, "msi", "validate", "-sice", "ICE91", str(archive.resolve())], check=True)
