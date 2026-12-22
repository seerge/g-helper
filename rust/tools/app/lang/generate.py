#!/usr/bin/env python3
"""由 G-Helper 的 Strings.*.resx 生成 Slint 翻译文件。

用法：python3 generate.py <g-helper 源码目录>
英文原文与 resx 完全相同的界面文字沿用 G-Helper 的译文；其余只有繁体和简体中文，
来自同目录的 chinese.json，其他语言保留英文。
"""
import json
import re
import sys
import xml.etree.ElementTree as xml
from pathlib import Path

here = Path(__file__).parent
strings = Path(sys.argv[1]) / "app" / "Properties"


def read(path):
    root = xml.parse(path).getroot()
    return {item.get("name"): item.findtext("value") for item in root.findall("data")}


english = read(strings / "Strings.resx")
key_of = {}
for key, text in english.items():
    key_of.setdefault(text, key)
source = "\n".join(path.read_text() for path in sorted((here.parent / "ui").glob("*.slint")))
# 带语境的文字写成 @tr("语境" => "原文")，在 chinese.json 中的键是 "语境|原文"。
string = r'"((?:[^"\\]|\\.)*)"'
# 与 resx 一样用真正的换行和引号比对。
plain = lambda text: re.sub(r"\\(.)", lambda found: {"n": "\n"}.get(found[1], found[1]), text)
found = re.findall(rf"@tr\((?:{string} => )?{string}", source)
wanted = sorted({(plain(context), plain(text)) for context, text in found})
own = json.loads((here / "chinese.json").read_text())

for path in sorted(strings.glob("Strings.*.resx")):
    language = path.name.split(".")[1]
    translated = read(path)
    column = {"zh-TW": 0, "zh-CN": 1}.get(language)
    entries = []
    for context, text in wanted:
        name = f"{context}|{text}" if context else text
        value = translated.get(key_of.get(text)) if text in key_of else None
        if column is not None and name in own:
            value = own[name][column]
        if value and value != text:
            prefix = f"msgctxt {json.dumps(context)}\n" if context else ""
            entries.append(prefix + f"msgid {json.dumps(text, ensure_ascii=False)}\nmsgstr {json.dumps(value, ensure_ascii=False)}\n")
        elif column is not None and name not in own and not value:
            print(f"{language}: {name}")
    target = here / language / "LC_MESSAGES" / "asus-laptop-control.po"
    target.parent.mkdir(parents=True, exist_ok=True)
    header = (
        'msgid ""\nmsgstr ""\n'
        f'"Language: {language}\\n"\n'
        '"Content-Type: text/plain; charset=UTF-8\\n"\n'
        '"Content-Transfer-Encoding: 8bit\\n"\n'
    )
    target.write_text(header + "\n" + "\n".join(entries))
    print(language, len(entries), "/", len(wanted))
