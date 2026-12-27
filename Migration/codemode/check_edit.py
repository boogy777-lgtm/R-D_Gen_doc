"""Independently check the Markdown and Word emitted by edit.js.txt."""
from pathlib import Path
import sys
from xml.etree import ElementTree
from zipfile import ZipFile


md = Path(sys.argv[1]).read_text(encoding="utf-8")
with ZipFile(sys.argv[2]) as package:
    root = ElementTree.fromstring(package.read("word/document.xml"))
paragraphs = ["".join(t.text or "" for t in p.findall(".//{*}t")) for p in root.findall(".//{*}p")]
for text in (
    "Проверка комплекта документации",
    "Проверить комплектность перед передачей документации.",
    "Комплекты проектной документации.",
    "ЛРИ — Лист регистрации изменений",
    "4 Порядок проверки",
    "4.1 Сверка",
    "Сверить состав комплекта с ведомостью.",
    "Первый выпуск",
):
    if md.replace("**ЛРИ**", "ЛРИ").count(text) != 1 or paragraphs.count(text) != 1:
        raise ValueError(f"Expected exactly one occurrence in each output: {text!r}")
for old in ("Исходное название", "Исходная область.", "Исходная цель.", "4 Нормативные ссылки"):
    if old in md or old in paragraphs:
        raise ValueError(f"Found outdated text in output: {old!r}")
