#!/usr/bin/env python3
"""Generate crates/asus-planner/src/keyboard/layout_data.rs from
app/Peripherals/Keyboard/AuraKeyboardLayouts.cs (pinned G-Helper source).

Usage: gen_layout_data.py <AuraKeyboardLayouts.cs> <output.rs>
"""
import re
import sys

src_path, out_path = sys.argv[1], sys.argv[2]
text = open(src_path, encoding="utf-8-sig").read()

KEY_RE = re.compile(r'new\("((?:[^"\\]|\\.)*)"((?:\s*,\s*-?[0-9.]+f)*)\)')
NUM_RE = re.compile(r'(-?[0-9.]+)f')


def unescape(s):
    out, i = [], 0
    while i < len(s):
        if s[i] == "\\":
            nxt = s[i + 1]
            out.append({"\\": "\\", '"': '"', "n": "\n", "t": "\t"}[nxt])
            i += 2
        else:
            out.append(s[i])
            i += 1
    return "".join(out)


def parse_keys(body):
    keys = []
    for m in KEY_RE.finditer(body):
        name = unescape(m.group(1))
        nums = [float(x) for x in NUM_RE.findall(m.group(2))]
        # KeyDef(Name, Width = 1f, Gap = 0f, Height = 1f, Top = 0f)
        defaults = [1.0, 0.0, 1.0, 0.0]
        vals = nums + defaults[len(nums):]
        keys.append((name, vals[0], vals[1], vals[2], vals[3]))
    return keys


def parse_row(line):
    line = line.strip().rstrip(",")
    if line.startswith("new KeyDef[] {"):
        body = line[len("new KeyDef[] {"):].rstrip("}")
        return parse_keys(body)
    m = re.match(r"Short\((-?[0-9.]+)f,(.*)\)$", line)
    if m:
        top = float(m.group(1))
        # Short: key with { Height = 0.5f, Top = top }
        return [(n, w, g, 0.5, top) for (n, w, g, _h, _t) in parse_keys(m.group(2))]
    raise ValueError("unknown row: " + line[:80])


lines = text.splitlines()
row_lists = {}  # name -> list of rows
order = []
i = 0
decl = re.compile(r"private static readonly List<KeyDef\[\]> (\w+) = new\((.*)\)\s*$")
while i < len(lines):
    m = decl.search(lines[i])
    if m:
        name, init = m.group(1), m.group(2)
        rows = []
        if init:
            g = re.match(r"(\w+)\.GetRange\((\d+), (\d+)\)$", init)
            if not g:
                raise ValueError(init)
            base = row_lists[g.group(1)]
            start, count = int(g.group(2)), int(g.group(3))
            rows = [list(r) for r in base[start:start + count]]
        assert lines[i + 1].strip() == "{"
        i += 2
        while lines[i].strip() != "};":
            rows.append(parse_row(lines[i]))
            i += 1
        row_lists[name] = rows
        order.append(name)
    i += 1

# Data dictionary
data_start = text.index("public static readonly Dictionary<string, LayoutData> Data = new()")
data_end = text.index("};", data_start)
data_text = text[data_start:data_end]
entry_re = re.compile(
    r'\["(\w+)"\] = new\((ToIso\()?(\w+)\)?,\s*new byte\[\] \{([^}]*)\}\)', re.S)
entries = []
for m in entry_re.finditer(data_text):
    ids = [int(x.strip(), 0) for x in m.group(4).split(",") if x.strip()]
    entries.append((m.group(1), bool(m.group(2)), m.group(3), ids))
assert len(entries) == data_text.count('"] = new('), "entry parse mismatch"

laptops_text = text[text.index("LaptopLayouts ="):]
laptops_text = laptops_text[:laptops_text.index("};")]
laptops = re.findall(r'\("(\w+)", "(\w+)"\)', laptops_text)


def const_name(name):
    s = re.sub(r"(?<=[a-z0-9])(?=[A-Z])", "_", name)
    s = re.sub(r"(?<=[A-Z])(?=[A-Z][a-z])", "_", s)
    return s.upper()


def rust_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def rust_f32(v):
    r = repr(float(v))
    if "e" in r:
        raise ValueError(r)
    return r


out = []
out.append("//! 由 AuraKeyboardLayouts.cs 生成的按键布局与 LedIds 数据，请勿手改。")
out.append("//! 生成脚本逐行解析 C# 源：`new(\"名\", 宽, 间隔, 高)` 补齐 KeyDef 默认值，")
out.append("//! `Short(top, ...)` 改写为 Height = 0.5、Top = top，`GetRange` 组合在生成时展开。")
out.append("#![allow(clippy::excessive_precision)]")
out.append("")
out.append("/// (名称, 宽, 间隔, 高, 顶部偏移)，与 C# KeyDef 字段顺序一致。")
out.append("pub(crate) type RawKey = (&'static str, f32, f32, f32, f32);")
out.append("pub(crate) type RawRows = &'static [&'static [RawKey]];")
out.append("")
for name in order:
    out.append(f"/// C# `{name}`")
    out.append(f"pub(crate) const {const_name(name)}: RawRows = &[")
    for row in row_lists[name]:
        out.append("    &[")
        for (n, w, g, h, t) in row:
            out.append(f"        ({rust_str(n)}, {rust_f32(w)}, {rust_f32(g)}, {rust_f32(h)}, {rust_f32(t)}),")
        out.append("    ],")
    out.append("];")
    out.append("")
out.append("/// C# `AuraKeyboardLayouts.Data`：(名称, 是否经 ToIso, 行来源, LedIds)，保持源顺序。")
out.append("pub(crate) const LAYOUTS: &[(&str, bool, RawRows, &[u8])] = &[")
for (name, iso, rows, ids) in entries:
    out.append(f"    (")
    out.append(f"        {rust_str(name)},")
    out.append(f"        {'true' if iso else 'false'},")
    out.append(f"        {const_name(rows)},")
    out.append("        &[" + ", ".join(str(x) for x in ids) + "],")
    out.append("    ),")
out.append("];")
out.append("")
out.append("/// C# `LaptopLayouts`：(型号片段, 布局名)，按源顺序匹配首个命中项。")
out.append("pub(crate) const LAPTOP_LAYOUTS: &[(&str, &str)] = &[")
for (model, layout) in laptops:
    out.append(f"    ({rust_str(model)}, {rust_str(layout)}),")
out.append("];")
out.append("")
open(out_path, "w", encoding="utf-8").write("\n".join(out))

# summary for tests
total_keys = {n: sum(len(r) for r in rows) for n, rows in row_lists.items()}
for (name, iso, rows, ids) in entries:
    print(name, "iso" if iso else "", rows, "rows", len(row_lists[rows]), "keys", total_keys[rows], "leds", len(ids), "first", ids[:3], "last", ids[-3:])
print("laptops", len(laptops), "entries", len(entries), "rowlists", len(order))
