"""Adds the newest release's iPhone app to website/source.json, the list AltStore
and SideStore read. Run after a release: python .github/source.py"""
import json, pathlib, subprocess

path = pathlib.Path(__file__).parents[1] / "website/source.json"
source = json.loads(path.read_text(encoding="utf-8"))
release = json.loads(subprocess.check_output(["gh", "release", "view", "-R", "skidium/Anora", "--json", "tagName,publishedAt,assets"]))
[ipa] = [a for a in release["assets"] if a["name"].endswith(".ipa")]
version = release["tagName"].removeprefix("v")
app = source["apps"][0]
new = {
    "version": version,
    "buildVersion": "1",
    "date": release["publishedAt"],
    "localizedDescription": f"What's new: https://github.com/skidium/Anora/releases/tag/v{version}",
    "downloadURL": ipa["url"],
    "size": ipa["size"],
    "sha256": ipa["digest"].removeprefix("sha256:"),
    "minOSVersion": "26.0",
}
app["versions"] = [new] + [v for v in app["versions"] if v["version"] != version]
# Older AltStore and SideStore versions read the newest one from the app itself.
app |= {"version": version, "versionDate": new["date"], "versionDescription": new["localizedDescription"], "downloadURL": new["downloadURL"], "size": new["size"]}
path.write_text(json.dumps(source, indent=2, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
print(version, ipa["url"])
