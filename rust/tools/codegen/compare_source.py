#!/usr/bin/env python3
"""逐项核对：G-Helper 源码里的设置键、型号名、文字和数值，移植版是不是都有。

用法：python3 compare_source.py <g-helper 源码目录>

  设置  config.json 的键
  型号  `ContainsModel` 的参数；同一个型号写在几处，移植版也要有几处
  译文  用到的 resx 文字，要一字不差；源码与别的文字拼接的，移植版也要拼接，写成整句就没有译文
  网址  要一字不差，大小写也算；用 base64 写的先解开
  文字  其他写死的字符串：提示、程序名、注册表键等，不分大小写；日志和 Windows API 的名称不算
  数值  三位以上的十六进制数：设备号、USB 编号、指令等

源码有而移植版没有的，要么补上，要么写进 `skipped.tsv` 并说明原因（内容末尾的 `*` 代表任意文字）；
其中已经用不到的行也算错。
有任何一项时以 1 退出。说“没有缺功能”之前先运行它。它只看名字在不在，不看行为对不对。
"""
import base64
import re
import sys
import xml.etree.ElementTree as xml
from collections import Counter
from pathlib import Path

here = Path(__file__).resolve().parent
root = here.parents[1]
if len(sys.argv) != 2:
    sys.exit(__doc__)
source = Path(sys.argv[1]) / "app"
app, libraries = root / "tools" / "app", list((root / "crates").glob("*/src"))

# 格子：C# 的 {0}、{name}，Rust 的 {}、{name}。C# 的格子里还可以有字符串。
HOLE = r"""\{(?:[^{}"]|"(?:[^"\\]|\\.)*")*\}"""
# 按次序匹配，所以引号里的 // 和注释里的引号都不会认错。
CSHARP = re.compile(
    rf"""(?P<verbatim>\$?@"(?:[^"]|"")*")|(?P<text>\$"(?:{HOLE}|[^"\\\n]|\\.)*"|"(?:[^"\\\n]|\\.)*")"""
    r"""|'(?:[^'\\\n]|\\.)+'|//[^\n]*|/\*.*?\*/|\bStrings\.(?P<resource>\w+)|(?P<open>[\w.]*)\(|(?P<close>\))"""
    r"""|\b(?P<number>0x[0-9a-fA-F]{3,})""",
    re.S,
)
RUST = re.compile(
    r"""b?r(?P<mark>\#*)"(?P<raw>.*?)"(?P=mark)|"(?P<text>(?:[^"\\]|\\.)*)"|'(?:[^'\\\n]|\\.[^'\n]*)'"""
    r"""|//[^\n]*|/\*.*?\*/|(?P<number>\b0x[0-9a-fA-F_]+|\b\d[\d_]*|\#[0-9a-fA-F]{6}\b)""",
    re.S,
)
# 只给日志看的名称，和 Windows API 的名称。`(?:\w+\.)*` 是调用它的对象。
QUIET = re.compile(
    r"(?:\w+\.)*(?:WriteLine|Append|\w*Exception|DeviceSet|DeviceInit|TUFKeyboard\w+|Write|WriteInput|ForEachAsync"
    r"|ApplyBrightness|SetTDP|DllImport(?:Attribute)?|Guid|SetWindowTheme|ManagementObjectSearcher|GetValue|GetField"
    r"|RegisterWindowMessage)|Set|new"
)


def plain(text):
    """转义还原成真正的字符。"""
    text = re.sub(r"\\\n\s*", "", text)
    text = re.sub(r"\\u\{?([0-9a-fA-F]{2,6})\}?", lambda found: chr(int(found[1], 16)), text)
    return re.sub(r"\\(.)", lambda found: {"n": "\n", "t": "\t", "r": "\r"}.get(found[1], found[1]), text)


def shape(text):
    return re.sub(HOLE, "{}", text)


def scan(name, text, calls=()):
    """一份 C# 里要核对的东西：（种类，内容）。`calls` 是外层的调用。"""
    calls = list(calls)
    for found in CSHARP.finditer(text):
        literal = found["verbatim"] or found["text"]
        if found["open"] is not None:
            calls.append(found["open"])
        elif found["close"] and calls:
            calls.pop()
        elif found["number"]:
            yield "数值", hex(int(found["number"], 16))
        elif found["resource"] in english:
            yield "译文", english[found["resource"]]
        elif literal:
            body = literal[literal.index('"') + 1 : -1]
            if literal.startswith("$"):
                for hole in re.findall(HOLE, body):
                    yield from scan(name, hole[1:-1], calls)
            body = shape(body.replace('""', '"') if found["verbatim"] else plain(body))
            call = calls[-1] if calls else ""
            if call.endswith("FromBase64String"):
                body = base64.b64decode(body).decode()
            before = text[max(0, found.start() - 20) : found.start()]
            # 后面还接着别的内容时，只比对开头。
            open_end = "{}" if text[found.end() :].lstrip().startswith("+") else ""
            if call.endswith("ContainsModel"):
                yield "型号", body
            elif re.fullmatch(r"[a-z0-9]+(?:_(?:[a-z0-9]+|\{\}))+_?", body) or (
                before.endswith("(")
                and re.fullmatch(r"AppConfig\.\w+" if name != "AppConfig.cs" else r"(?:Get|Is)\w*", call)
            ):
                yield "设置", body + open_end
            # 日志参数的默认值，和按名称取的 WMI 属性。
            elif not any(QUIET.fullmatch(call) for call in calls) and not re.search(r"\blog = $|\w\[$", before):
                for part in re.split(r"\{\}|\n", body):
                    part = part.strip(" :,()•-+.")
                    if "://" in part:
                        yield "网址", part
                    elif re.search("[A-Za-z]{3}", part) and re.search("[A-Z]| ", part):
                        yield "文字", part


def designed(text, logic):
    """设计器写的文字，后来没有换掉的才是使用者看到的。"""
    for control, body in re.findall(r'\b(\w+)\.Text = "((?:[^"\\]|\\.)*)"', text):
        if not re.search(rf"\b{control}\.Text\s*=[^=]", logic) and re.search("[A-Z][a-z]| ", body) and body[0].isupper():
            yield "文字", plain(body)


def files(*folders):
    """移植版的文件和内容，测试不算。"""
    for path in (path for folder in folders for path in folder.rglob("*") if path.suffix in (".rs", ".slint")):
        if not path.name.endswith("tests.rs"):
            yield path, re.sub(r"\n#\[cfg\(test\)\]\nmod \w+ \{.*?\n\}", "", path.read_text(), flags=re.S)


def ported():
    """移植版的字符串和数值。数值写成十六进制。"""
    for _, text in files(app / "src", app / "ui", *libraries):
        for found in RUST.finditer(text):
            if found["raw"] is not None:
                yield found["raw"]
            elif found["text"] is not None:
                yield plain(found["text"])
            elif number := (found["number"] or "").replace("_", ""):
                yield hex(int(number.removeprefix("#"), 10 if number.isdigit() else 16))


written = Counter(ported())
port = set(written)
shapes = {shape(text) for text in port}
exact = "\n".join(port)
folded = {text.lower() for text in port}
together = "\n".join(folded).replace("\\\\", "\\")
# 拼出来的设置键，例如 `keyboard_{state}{zone}`；格子里只能是移植版另外写着的字符串。
composed = [text.split("{}") for text in shapes if re.fullmatch(r"(?=.*_)(?=.*[a-z])[a-z0-9_]*(?:\{\}[a-z0-9_]*)+", text)]


def composes(parts, text):
    if not text.startswith(parts[0]):
        return False
    text, rest = text[len(parts[0]) :], parts[1:]
    if not rest:
        return not text
    starts = (text[:end] for end in range(len(text) + 1))
    return any((not start or start in port or start.isdigit()) and composes(rest, text[len(start) :]) for start in starts)


def present(kind, text):
    if kind == "设置":
        # 源码的 `GetMode("x")` 读的是 `x_<模式>`。
        return (
            {text, text + "_{}"} & shapes
            or (text.endswith(("{}", "_")) and any(found.startswith(text.removesuffix("{}")) for found in shapes))
            or any(composes(parts, text) for parts in composed)
        )
    if kind in ("型号", "数值"):
        return text in port
    if kind == "译文":
        return shape(text.replace("G-Helper", "GHelper_Rust")) in shapes
    if kind == "网址":
        return text in exact
    text = re.sub(r"^hkey_(?:local_machine|current_user)\\", "", text.lower().replace("\\\\", "\\"))
    # “M1 Action”这类由两段拼成。
    return text in together or any(text[:end] in folded and text[end:] in folded for end in range(1, len(text)))


entries = xml.parse(source / "Properties" / "Strings.resx").getroot().findall("data")
english = {entry.get("name"): entry.findtext("value").replace("corrutpted", "corrupted") for entry in entries}
code = {
    path.relative_to(source).as_posix(): path.read_text(encoding="utf-8-sig", errors="replace")
    for path in sorted(source.rglob("*.cs"))
    if "obj/" not in path.as_posix() and path.parent.name != "Properties"
}
counts, missing = {"设置": Counter(), "型号": Counter(), "译文": Counter(), "网址": Counter(), "文字": Counter(), "数值": Counter()}, {}
for name, text in code.items():
    found = [item for item in scan(name, text) if not name.endswith(".Designer.cs") or item[0] == "译文"]
    if name.endswith(".Designer.cs"):
        found += designed(text, code.get(name.replace(".Designer", ""), ""))
    for kind, item in found:
        counts[kind][item] += 1
        if not present(kind, item) or (kind == "型号" and written[item] < counts[kind][item]):
            missing[kind, item] = name

rows = [line.split("\t") for line in (here / "skipped.tsv").read_text().splitlines()]
problems = [f"源码里找不到任何{kind}，请检查目录" for kind, items in counts.items() if not items]
problems += [f"skipped.tsv 的每一行应是 种类、内容、原因：{row}" for row in rows if len(row) != 3 or not row[2]]
skipped = {(row[0], plain(row[1])) for row in rows if len(row) == 3}


def covers(row, item):
    return row == item or (row[0] == item[0] and row[1].endswith("*") and item[1].startswith(row[1][:-1]))


for item, name in missing.items():
    if not any(covers(row, item) for row in skipped):
        problems.append(f"{item[0]}\t{item[1]}\t{name}")
JOINED = re.compile(r'''"([^"\\{}]+)"\s*\+\s*(?:Properties\.)?Strings\.(\w+)|\bStrings\.(\w+)\s*\+\s*"([^"\\{}]+)"''')
for name, text in code.items():
    for before, first, second, after in JOINED.findall(text):
        whole = (before + english[first or second] + after).strip()
        if whole != english[first or second].strip() and whole in port:
            problems.append(f"没有拼接\t{whole}\t{name}")
problems += [f"skipped.tsv 里已经用不到：{row}" for row in sorted(skipped) if not any(covers(row, item) for item in missing)]
print("、".join(f"{kind} {len(items)}" for kind, items in counts.items()) + f"，说明过的例外 {len(skipped)}")
if problems:
    sys.exit("\n".join(problems))
