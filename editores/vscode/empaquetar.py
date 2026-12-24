"""Crea fragua.vsix, que VS Code y Cursor instalan con `code --install-extension fragua.vsix`."""
import json
import pathlib
import zipfile

here = pathlib.Path(__file__).parent
p = json.loads((here / "package.json").read_text(encoding="utf-8"))
about = json.loads((here / "package.nls.json").read_text(encoding="utf-8"))["description"]
manifest = f"""<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
  <Metadata>
    <Identity Language="en-US" Id="{p['name']}" Version="{p['version']}" Publisher="{p['publisher']}"/>
    <DisplayName>{p['displayName']}</DisplayName>
    <Description xml:space="preserve">{about}</Description>
    <Categories>{','.join(p['categories'])}</Categories>
    <Properties><Property Id="Microsoft.VisualStudio.Code.Engine" Value="{p['engines']['vscode']}"/></Properties>
  </Metadata>
  <Installation><InstallationTarget Id="Microsoft.VisualStudio.Code"/></Installation>
  <Dependencies/>
  <Assets><Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true"/></Assets>
</PackageManifest>
"""
types = """<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension=".json" ContentType="application/json"/><Default Extension=".js" ContentType="application/javascript"/><Default Extension=".vsixmanifest" ContentType="text/xml"/></Types>
"""
out = here / "fragua.vsix"
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("extension.vsixmanifest", manifest)
    z.writestr("[Content_Types].xml", types)
    for f in sorted(here.rglob("*")):
        if f.suffix in (".js", ".json"):
            z.write(f, "extension/" + f.relative_to(here).as_posix())
print(f"{out} ({out.stat().st_size // 1024} kB)")
