#!/usr/bin/env python3
"""由 G-Helper 的 Strings.*.resx 生成译文。

用法：python3 generate.py [--check] <g-helper 源码目录>

- `<语言>/LC_MESSAGES/*.po`：`ui/*.slint` 里 `@tr` 的文字。
- `words.tsv`：`src/**/*.rs` 里 `t!` 的文字；第一行是语言，第一列是英文原文。

译文按英文原文查找，所以源码已有的文字要照抄。源码没有的只有繁体和简体中文，来自同目录的
chinese.json（`.slint`）或 `t!` 本身，其他语言显示英文。
`--check` 只比对，生成的文件不是最新时以 1 退出。
"""
import json
import re
import sys
import xml.etree.ElementTree as xml
from pathlib import Path

here = Path(__file__).resolve().parent
arguments = [argument for argument in sys.argv[1:] if argument != "--check"]
if len(arguments) != 1:
    sys.exit(__doc__)
strings = Path(arguments[0]) / "app" / "Properties"
CHINESE = {"zh-TW": 0, "zh-CN": 1}
# 源码的错字和程序的名称；这里按移植版的写法查找。
CHANGED = {"corrutpted": "corrupted", "G-Helper": "GHelper_Rust"}
# 源码显示时才把这几条里的 60 换成最低刷新率。
RATES = ("AutoRefreshTooltip", "MinRefreshTooltip")
# 源码用 Windows 的 MessageBox，按钮文字由系统翻译，resx 里没有。
BUTTONS = {
    "Yes": {
        "ar": "نعم", "cs-CZ": "Ano", "da": "Ja", "de": "Ja", "es": "Sí", "fr": "Oui", "hu": "Igen",
        "id": "Ya", "it": "Sì", "ja": "はい", "ko": "예", "lt": "Taip", "pl": "Tak", "pt-BR": "Sim",
        "pt-PT": "Sim", "ro": "Da", "tr": "Evet", "uk": "Так", "vi": "Có",
    },
    "No": {
        "ar": "لا", "cs-CZ": "Ne", "da": "Nej", "de": "Nein", "es": "No", "fr": "Non", "hu": "Nem",
        "id": "Tidak", "it": "No", "ja": "いいえ", "ko": "아니요", "lt": "Ne", "pl": "Nie",
        "pt-BR": "Não", "pt-PT": "Não", "ro": "Nu", "tr": "Hayır", "uk": "Ні", "vi": "Không",
    },
}


def read(path):
    root = xml.parse(path).getroot()
    found = {item.get("name"): item.findtext("value") for item in root.findall("data")}
    for theirs, ours in CHANGED.items():
        found = {key: text.replace(theirs, ours) for key, text in found.items()}
    return found | {key: found[key].replace("60", "{0}") for key in RATES if key in found}


# 字符串字面量；与 resx 一样用真正的换行和引号比对。
STRING = r'"((?:[^"\\]|\\.)*)"'


def plain(text):
    return re.sub(r"\\(.)", lambda found: {"n": "\n"}.get(found[1], found[1]), text)


def sources(folder, pattern):
    return "\n".join(path.read_text() for path in sorted((here.parent / folder).rglob(pattern)))


english = read(strings / "Strings.resx")


def key_of(text, context=""):
    """几个键的英文相同时，用与英文同名的那个，例如 `Off` 而不是 `BacklightOff`。
    语境是键的前缀：@tr("Matrix" => "Off") 是 `MatrixOff`，没有这样的键就没有译文。"""
    keys = [key for key, value in english.items() if value == text and key.startswith(context)]
    return text if text in keys else next(iter(keys), None)


translations = {path.name.split(".")[1]: read(path) for path in sorted(strings.glob("Strings.*.resx"))}
if missing := [text for text, words in BUTTONS.items() if set(words) | set(CHINESE) != set(translations)]:
    sys.exit(f"BUTTONS 的语言与源码不同：{missing}")


def translation(language, text, context=""):
    """源码的译文；没有译文或与英文相同时是空字符串。"""
    if text in BUTTONS:
        value = BUTTONS[text].get(language)
    else:
        value = translations[language].get(key_of(text, context))
    return value if value and value != text else ""


def written_out(text):
    """源码把数字写在文字里，这里是 `{0}`：按原文查不到，其他语言就没有译文。"""
    if "{0}" not in text or key_of(text):
        return []
    pattern = re.escape(text).replace(re.escape("{0}"), r"\d+")
    return [value for value in english.values() if re.fullmatch(pattern, value)]


def gettext(own):
    """`.slint` 的译文。"""
    # @tr("语境" => "原文") 在 chinese.json 中的键是 "语境|原文"。
    found = re.findall(rf"@tr\((?:{STRING} => )?{STRING}", sources("ui", "*.slint"))
    wanted = sorted({(plain(context), plain(text)) for context, text in found})
    names = {f"{context}|{text}" if context else text for context, text in wanted}
    if hidden := {text: found for _, text in wanted if (found := written_out(text))}:
        problems.append(f"源码有译文，但数字写在文字里：{hidden}")
    if unused := sorted(set(own) - names):
        problems.append(f"chinese.json 里没有用到：{unused}")
    for language in translations:
        entries = []
        for context, text in wanted:
            name = f"{context}|{text}" if context else text
            if language in CHINESE and name in own:
                value = own[name][CHINESE[language]]
            else:
                value = translation(language, text, context)
                if language in CHINESE and not value:
                    problems.append(f"{language} 没有译文：{name}")
            if value and value != text:
                quoted = [json.dumps(part, ensure_ascii=False) for part in (context, text, value)]
                prefix = f"msgctxt {quoted[0]}\n" if context else ""
                entries.append(f"{prefix}msgid {quoted[1]}\nmsgstr {quoted[2]}\n")
        header = (
            'msgid ""\nmsgstr ""\n'
            f'"Language: {language}\\n"\n'
            '"Content-Type: text/plain; charset=UTF-8\\n"\n'
            '"Content-Transfer-Encoding: 8bit\\n"\n'
        )
        yield f"{language}/LC_MESSAGES/asus-laptop-control.po", header + "\n" + "\n".join(entries)


def table():
    """`t!` 的译文。"""
    languages = [language for language in translations if language not in CHINESE]
    used = {plain(text) for text in re.findall(rf"\bt!\(\s*{STRING}", sources("src", "*.rs"))}
    rows = [["", *languages]]
    for text in sorted(used & set(english.values())):
        row = [text, *(translation(language, text) for language in languages)]
        if any(row[1:]):
            rows.append(row)
    if broken := [row[0] for row in rows if any(re.search(r"[\t\r\n]", cell) for cell in row)]:
        problems.append(f"words.tsv 装不下有换行或制表符的文字：{broken}")
    yield "words.tsv", "".join("\t".join(row) + "\n" for row in rows)


problems = []
files = dict([*gettext(json.loads((here / "chinese.json").read_text())), *table()])
# 源码的译文偶尔把换行写成反斜杠和 n，界面上会原样显示。
problems += [f"{name} 有字面的 \\n" for name, text in files.items() if name == "words.tsv" and "\\n" in text]
problems += [f"{name} 有字面的 \\n" for name, text in files.items() if name.endswith(".po") and "\\\\n" in text]
if "--check" in sys.argv:
    current = lambda name: (here / name).read_text() if (here / name).exists() else None
    problems += [f"{name} 不是最新的" for name, text in files.items() if current(name) != text]
elif not problems:
    for name, text in files.items():
        (here / name).parent.mkdir(parents=True, exist_ok=True)
        (here / name).write_text(text)
print(f"{len(translations)} 种语言，words.tsv 有 {files['words.tsv'].count(chr(10)) - 1} 段文字")
if problems:
    sys.exit("\n".join(problems))
