"""Generate eight real CLI release/reopen scenarios for each supported document type."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

from compare_pairs import KINDS, audit
from corpus import SCENARIOS

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "Migration/fixtures"
REFERENCE = FIXTURES / "reference"
LOGO = ROOT / "Assets/Burservis_B.png"
TABLE = "| Канал | Результат |\n|---|---|\n| AI-07 | Проверено |"


def cli(binary, work, *args):
    result = subprocess.run([binary, *args, "--json"], cwd=work, capture_output=True, timeout=60)
    if result.returncode:
        raise RuntimeError(f"{args} failed: {(result.stdout + result.stderr).decode(errors='replace')}")
    response = json.loads(result.stdout)
    if response["v"] != 1 or not response["ok"]:
        raise ValueError(response)
    return response


def execute(binary, work, job):
    (work / "job.json").write_text(json.dumps(job), encoding="utf-8")
    response = cli(binary, work, "run", "--request", "job.json")
    if response["state"] != "completed":
        raise ValueError(response)
    for artifact in response["files"].values():
        if hashlib.sha256((work / artifact["path"]).read_bytes()).hexdigest() != artifact["sha256"]:
            raise ValueError(f"Incorrect CLI checksum: {artifact}")
    return work / job["output"]["dir"]


def revision(number):
    return dict(op="revision.append", value=dict(date=f"2{number}.12.2026", author=f"Автор {number}",
                                                 reviewer="Проверяющий", description=f"Выпуск {number}"))


def fields(**changes):
    return [dict(op="set", field=key.replace("__", "."), value=value) for key, value in changes.items()]


def scenario(kind, case, count):
    ops = fields(meta__title=f"Проверка комплекта {kind}", meta__approver="Руководитель",
                 meta__protocol="Р-01", body__purpose="Контроль ввода", body__scope="Стенд")
    ops += [dict(op="edit", id="s4", value=dict(body="Сверить состав комплекта.")), revision(1)]
    if case == "minimal":
        return ops + [dict(op="remove", id=f"s{i}") for i in range(count + 3, 4, -1)]
    if case == "empty":
        return ops
    ops += fields(body__primary_training="Вводное", body__recurrent_training="Ежегодно",
                  body__parent_document="BASE-001")
    ops += [
        dict(op="add", field="body.related_documents", value="REF-002"),
        dict(op="add", field="body.terms", value=dict(term="ЛРИ", definition="Лист регистрации изменений")),
        dict(op="add", field="body.appendices", value=dict(
            title="Протокол", body="Измерения", tables=[dict(title="Проверки", body=TABLE)])),
    ]
    if case == "full":
        for key, value in dict(division="SD", discipline="PRO", index="А", language="Rus").items():
            ops += [dict(op="set", field=f"meta.{key}_enabled", value=True),
                    dict(op="set", field=f"meta.{key}_code", value=value)]
        ops += fields(meta__department="Разработка", meta__owner="Руководитель проекта",
                      meta__footer_text="Экземпляр стенда")
        ops.append(dict(op="extra.set", field="extra.tags", value=["испытания", "архив"]))
        ops.extend(dict(op="edit", id=f"s{i}", value=dict(body=f"Сверить пункт {i}."))
                   for i in range(4, count + 4))
    elif case == "appendices":
        tables = [dict(title="Каналы", body=TABLE), dict(title="Выходы", body=TABLE.replace("AI", "DO"))]
        ops.extend(dict(op="add", field="body.appendices",
                        value=dict(title=f"Лист {i}", body=f"Замеры {i}", tables=tables)) for i in (2, 3))
    elif case == "media":
        text = f"![Логотип](media/{LOGO.name})\n\n[Реестр](https://example.org/a)\n\n{TABLE}"
        ops.append(dict(op="edit", id="s4", value=dict(body=text)))
    elif case == "history":
        ops += [revision(2), revision(3)]
    elif case == "large":
        ops.extend(dict(op="add", field="body.sections", parent_id="s4",
                        value=dict(title=f"Канал {i}", body=f"Проверка канала AI-{i}."))
                   for i in range(1, 161))
    else:
        raise ValueError(case)
    return ops


def existing(work, kind, sections):
    # Exercise an independently authored Markdown file with a BOM, Windows line endings
    # and different date formats in the front matter and the revision history.
    header = (REFERENCE / "ST-001.md").read_text(encoding="utf-8-sig").split("---")[1].strip()
    values = dict(doc_id=f"{kind}-009", doc_type=kind, title="До переноса", author="Автор 1",
                  approver="Руководитель", protocol="Р-01", effective_date="2026-12-21")
    for line in header.splitlines():
        key = line.split(":")[0]
        if key in values:
            header = header.replace(line, f"{key}: {values[key]}")
    content = ["---", header.replace("\n", "\r\n"), "---", "", "## 1 Цель", "", "Контроль ввода", "", "## 2 Область применения",
               "", "Стенд", "", "## 3 Термины и определения", "", "- **КИП** — Контрольно-измерительные приборы"]
    for i, section in enumerate(sections, 4):
        content += ["", f"## {i} {section['Title']}", "", section["Body"].rstrip()]
        if i == 4:
            content += ["", "### 4.1 Сохранённый узел", "", "Текст исходника"]
    content += ["", "## Обучение", "", "### Первичное обучение", "", "Вводное", "",
                "### Повторное обучение", "", "Ежегодно", "", "## Ссылки", "",
                "### Родительский документ", "", "[[BASE-001]]", "", "### Связанные документы",
                "", "- [[REF-002]]", "", "## Лист регистрации изменений", "",
                "| Дата ред. | Номер ред. | Разработал | Проверил | Краткое описание изменений |",
                "| :--- | :--- | :--- | :--- | :--- |", "| 21.12.2026 | 1 | Автор 1 | Проверяющий | Выпуск 1 |",
                "", "## Приложение 1", "", "Протокол", "", "Стенд", "", "### Таблица 1: Замеры", "", "До измерения"]
    (work / "docs/original.md").write_bytes("\n".join(content).encode("utf-8-sig"))
    return fields(meta__title="Проверка после переноса") + [
        dict(op="add", field="body.sections", parent_id="s4", ref="part", value=dict(title="Сверка", body="Передача")),
        dict(op="add", field="body.sections", parent_id="part", value=dict(title="Этап", body="Пуск")),
        dict(op="move", id="part", direction="up"),
        dict(op="edit", id="a1", value=dict(title="Протокол измерения")),
        dict(op="edit", id="a1.t1", value=dict(body=TABLE)),
        dict(op="add", field="body.appendices.tables", parent_id="a1", value=dict(title="Поверка", body="Принято")),
        revision(2),
    ]


def capture(binary, work, corpus, case, kind, sections):
    doc_id = f"{kind}-009"
    docs = work / "docs"
    docs.mkdir()
    if case == "media":
        (docs / "media").mkdir()
        shutil.copyfile(LOGO, docs / "media" / LOGO.name)
    if case == "resaved":
        ops = existing(work, kind, sections)
        original = cli(binary, work, "inspect", "--input", "docs/original.md", "--node", "a1.t1")
        if original["node"]["body"] != "До измерения":
            raise ValueError(original)
        source = dict(file="docs/original.md", if_match=original["etag"])
    else:
        ops = scenario(kind, case, len(sections))
        source = dict(new=dict(type=kind, doc_id=doc_id))
    for stage in ("rust", "reopened"):
        job = dict(v=1, request_id=f"{doc_id}-{stage}", source=source, ops=ops,
                   output=dict(mode="release", dir=f"out/{stage}", formats=["md", "docx"]))
        release = execute(binary, work, job)
        dest = corpus / case / stage
        dest.mkdir(exist_ok=True, parents=True)
        for ext in (".md", ".docx"):
            shutil.copyfile(release / (doc_id + ext), dest / (doc_id + ext))
        if case == "media":
            if (release / "media" / LOGO.name).read_bytes() != LOGO.read_bytes():
                raise ValueError(f"{release}: media not preserved")
            shutil.copytree(release / "media", dest / "media", dirs_exist_ok=True)
        if stage == "rust":
            file = f"out/{stage}/{doc_id}.md"
            node = {"large": "s4.160", "resaved": "s4.1.1"}.get(case, "s4")
            saved = cli(binary, work, "inspect", "--input", file, "--node", node,
                        "--select", "body.sections,body.change_log,meta.author", "--limit", "200")
            n = {"history": 3, "resaved": 2}.get(case, 1)
            if (saved["type"] != kind or saved["doc_id"] != doc_id or saved["revision"] != str(n)
                    or saved["fields"]["meta.author"] != f"Автор {n}"
                    or len(saved["fields"]["body.change_log"]) != n or saved["node"]["id"] != node):
                raise ValueError(f"{case}/{doc_id}: invalid saved model")
            source, ops = dict(file=file, if_match=saved["etag"]), []


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("corpus", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    for line in (ROOT / "Migration/inputs.sha256").read_text(encoding="utf-8").splitlines():
        digest, name = line.split("  ", 1)
        if hashlib.sha256((ROOT / name).read_bytes()).hexdigest() != digest:
            raise ValueError(f"changed fixture or asset: {name}")
    types = json.loads((REFERENCE / "contract.json").read_bytes())["Types"]
    args.corpus.mkdir(parents=True)
    for name in ("draft", "release", "rich-release"):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            (folder / "docs/media").mkdir(parents=True)
            shutil.copyfile(LOGO, folder / "docs/media" / LOGO.name)
            job = json.loads((FIXTURES / (name + ".json")).read_bytes())
            dest = execute(binary, folder, job)
            if name != "draft":
                audit(dest / (job["source"]["new"]["doc_id"] + ".docx"))
            shutil.copytree(dest, args.corpus / "reference" / dest.name)
    for case in SCENARIOS:
        for kind in KINDS:
            print(case, kind, flush=True)
            with tempfile.TemporaryDirectory() as work:
                capture(binary, Path(work), args.corpus, case, kind, types[kind])


if __name__ == "__main__":
    main()
