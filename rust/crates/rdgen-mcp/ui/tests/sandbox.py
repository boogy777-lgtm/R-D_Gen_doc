"""Browser regression tests for the shipped bytes, using a fixture transport only.

Run with Python Playwright and its Chromium (or set RDGEN_CHROMIUM). These are
not host acceptance tests. No network, workspace, user profile or model access.
"""

import json
import os
import re
from pathlib import Path
from playwright.sync_api import expect, sync_playwright


HTML = Path(__file__).resolve().parents[1].joinpath("editor.html").read_text(encoding="utf-8")
XSS = '<img src="https://invalid.invalid/" onerror="alert(1)">'
TYPES = ["Code", "Policy", "BP", "ST", "PM", "WM", "Basis"]


class Fixture:
    def __init__(self):
        self.body = "Сверить состав комплекта. " + XSS
        self.title = "Инструкция"
        self.kind = "ST"
        self.version = "v1"
        self.job = {"state": "unknown"}
        self.offers = [{"id": "s4.1", "value": "Сверить с ведомостью."}, {"id": "meta.title", "value": XSS}]
        self.calls = []
        self.pending = None
        self.document = "ST-001"

    def opened(self):
        return {"document": self.document, "section": "4.1", "session": self.version, "etag": self.version}

    def call(self, name, args):
        self.calls.append((name, args))
        if args.get("session", self.version) != self.version:
            return {"ok": False, "code": "CONFLICT", "message": "Файл изменился"}
        if name == "rdgen_view":
            page = {
                "ok": True, "etag": self.version, "doc_id": self.document, "type": self.kind, "revision": "1",
                "fields": {"meta.title": self.title, "meta.department": "НИОКР", "meta.division_enabled": False},
                "schema": [
                    {"key": k, "kind": t, "operations": ["set"], "placeholder": "", "required": True}
                    for k, t in (("meta.title", "text"), ("meta.department", "text"), ("meta.division_enabled", "boolean"))
                ],
                "missing": [] if self.title else ["meta.title"],
                "sections": [
                    {"id": "s4", "number": "4", "title": "Ссылки"},
                    {"id": "s4.1", "number": "4.1", "title": "Сверка", "parent_id": "s4"},
                ],
                "proposals": self.offers
            }
            if args.get("section"):
                item = next(s for s in page["sections"] if s["number"] == args["section"])
                page["node"] = {**item, "body": self.body if item["id"] == "s4.1" else "Исходные ссылки"}
            return page
        if name == "rdgen_documents":
            return {
                "types": TYPES, "catalogs": {}, "suggestions": {t: t + "-002" for t in TYPES},
                "templates": [{"doc_type": t, "name": "synthetic"} for t in TYPES],
                "documents": [{"doc_id": "ST-001", "title": self.title, "revision": "1", "path": "docs/Другой.md"}]
            }
        if name == "rdgen_open":
            self.document = args["document"]
            if "type" in args:
                self.kind = args["type"]
                self.title = ""
                assert args["template"] == "synthetic"
            return self.opened()
        if name == "rdgen_preview":
            return {"state": "dry_run", "missing": [], "request_id": "req-" + args["mode"], "markdown": XSS}
        if name == "rdgen_submit":
            assert args["request_id"] == "req-" + args["mode"]
            self.pending = args
            return {"state": "pending", "phase": "confirm", "request_id": args["request_id"]}
        if name == "rdgen_status":
            if self.pending:
                assert args["request_id"] == self.pending["request_id"]
                files = {"md": {"path": "docs/ST-001.md"}}
                if self.pending["mode"] == "save":
                    self.body = next(x["value"] for x in self.pending["changes"] if x["id"] == "s4.1")
                    self.version += "-saved"
                else:
                    assert not self.pending["changes"]
                    files["docx"] = {"path": "out/ST-001.docx"}
                self.job = {"state": "completed", "request_id": args["request_id"], "files": files,
                            "manifest": "out/manifest.json", "doc_id": self.document}
                self.pending = None
            return self.job
        raise AssertionError(name)


def mount(browser, fixture, caps=None, *, reject=False, width=790, fallback=False,
          html=HTML, raw=False, theme="dark"):
    page = browser.new_page(viewport={"width": width + 10, "height": 900})
    page.set_default_timeout(7000)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.on("console", lambda m: errors.append(m.text))
    # Chromium site isolation needs a committed top-level site before
    # navigating a sandboxed srcdoc frame. Intercept it in memory. Block
    # everything else and record even unsuccessful network attempts.
    origin = "https://rdgen.test/"
    frame_html = f'<body style="margin:0"><iframe width="{width}" height="880" sandbox="allow-scripts"></iframe>'
    page.route("**/*", lambda route: route.abort())
    page.route(origin, lambda route: route.fulfill(content_type="text/html", body=frame_html), times=1)
    page.goto(origin)
    page.on("request", lambda r: errors.append(r.url))
    page.expose_function("rpc", fixture.call)
    page.evaluate("""({html, opened, caps, reject, fallback, raw, theme}) => {
      const frame = document.querySelector("iframe");
      const send = msg => frame.contentWindow.postMessage({jsonrpc:'2.0', ...msg}, '*');
      window.deliveries = [];
      window.methods = [];
      window.addEventListener('message', async ({data:{id, method, params}}) => {
        window.methods.push(method);
        if (method === 'ui/initialize') {
          send({id,result:{protocolVersion:params.protocolVersion, hostInfo:{name:'fixture',version:'1'},
            hostContext:{theme}, hostCapabilities:{serverTools:{}, ...caps}}});
        } else if (method === 'ui/notifications/initialized') {
          send({method:'ui/notifications/tool-input', params:{arguments:{document:opened.document, section:'4.1'}}});
          if (!fallback) send({method:'ui/notifications/tool-result',
            params:{content:[{type:'text', text:JSON.stringify(opened)}]}});
        } else if (method === 'tools/call') {
          const value = await window.rpc(params.name, params.arguments);
          if (raw) send({id, result:value});
          else if (value.ok === false || ['rdgen_open','rdgen_status'].includes(params.name)) {
            send({id,result:{content:[{type:'text', text:JSON.stringify(value)}], isError:value.ok===false}});
          } else send({id,result:{content:[], structuredContent:value}});
        } else if (method === 'ui/message' || method === 'ui/update-model-context') {
          window.deliveries.push([method,params]);
          send(reject ? {id,error:{code:-32000,message:'denied'}} : {id,result:{}});
        }
      });
      frame.srcdoc = html;
    }""", {"html": html, "opened": fixture.opened(), "caps": caps or {}, "reject": reject,
            "fallback": fallback, "raw": raw, "theme": theme})
    frame = page.frame_locator("iframe")
    expect(frame.locator("#heading")).to_contain_text("4.1")
    return page, frame.locator, errors


def select_fragment(q):
    q("#body").evaluate("e => e.setSelectionRange(0,7)")
    q("#ask").click()
    q("#question").fill("Достаточно?")
    packet = json.loads(q("#packet").input_value())
    assert packet == {"document": "ST-001", "revision": "1", "etag": "v1",
                      "fragment": "Сверить", "question": "Достаточно?"}


def test_selection(browser):
    for caps, reject in [({}, False), ({"message": {"text": {}}}, True),
                         ({"message": {"text": {}}, "updateModelContext": {"text": {}}}, False)]:
        page, q, errors = mount(browser, Fixture(), caps, reject=reject, width=354, fallback=reject)
        select_fragment(q)
        assert not page.evaluate("window.deliveries")
        assert q('body').evaluate('e => e.scrollWidth <= window.innerWidth')
        if caps.get("message"):
            q("#send").click()
            expect(q("#delivery")).to_contain_text("не подтвердил" if reject else "принял")
            assert page.evaluate("window.deliveries[0][0]") == "ui/message"
            assert XSS not in json.dumps(page.evaluate("window.deliveries"))
            if not reject:
                select_fragment(q)
                q("#context").click()
                expect(q("#delivery")).to_contain_text("контекст")
                assert page.evaluate("window.deliveries[1][0]") == "ui/update-model-context"
        else:
            expect(q("#send")).to_be_hidden()
            expect(q("#context")).to_be_hidden()
            expect(q("#delivery")).to_contain_text("Скопируйте")
        assert not errors, errors
        page.close()


def test_editor(browser):
    fixture = Fixture()
    page, q, errors = mount(browser, fixture)
    q(".fold").click()
    expect(q('[data-section="4.1"]')).to_be_hidden()
    q("#filter").fill("Сверка")
    expect(q('[data-section="4.1"]')).to_be_visible()
    q("#filter").fill("")
    q(".fold").click()
    for _ in range(5):
        for number in ("4", "4.1"):
            q(f'[data-section="{number}"]').click()
            expect(q(f'[data-section="{number}"]')).to_have_attribute("aria-current", "true")
    assert len(fixture.calls) == 11 and {name for name, _ in fixture.calls} == {"rdgen_view"}
    assert not page.evaluate("window.deliveries")
    q("#suggestions").click()
    q("#proposals .comparison").last.get_by_text("Отклонить").click()
    q("#proposals").get_by_text("Принять").click()
    q("#refresh").click()
    expect(q("#proposals")).to_contain_text("Нет новых предложений")
    q("#outline").click()
    expect(q("#title")).to_have_text("Инструкция")
    expect(q("#body")).to_have_value("Сверить с ведомостью.")
    q("#body").fill("Сверить по ведомости.")
    q("#markdown").click()
    expect(q("#source")).to_contain_text(XSS)
    expect(q("img")).to_have_count(0)
    expect(q("#preview-release")).to_be_disabled()
    assert not any(name == "rdgen_submit" for name, _ in fixture.calls)
    q("#submit").click()
    expect(q("#progress")).to_contain_text("подтверждения")
    q("#status-refresh").click()
    expect(q("#progress")).to_contain_text("Завершено")
    expect(q("#preview-release")).to_be_enabled()
    q("#preview-release").click()
    q("#submit").click()
    expect(q("#files")).to_contain_text("ST-001.docx", timeout=7000)
    expect(q("#files")).to_contain_text("manifest.json")
    assert [args["mode"] for name, args in fixture.calls if name == "rdgen_submit"] == ["save", "release"]
    page.close()
    assert not errors, errors
    page, q, errors = mount(browser, fixture)
    q("#tab-checks").click()
    expect(q("#files")).to_contain_text("ST-001.docx")
    q("#tab-viewer").click()
    q("#body").fill("Правка пользователя")
    fixture.version = "v3"
    fixture.body = "Правка в Obsidian"
    q("#markdown").click()
    expect(q("#conflict")).to_be_visible()
    q("#compare").click()
    expect(q("#versions")).to_contain_text("Правка пользователя")
    expect(q("#versions")).to_contain_text("Правка в Obsidian")
    q("#discard-version").click()
    expect(q("#body")).to_have_value("Правка в Obsidian")
    assert not errors, errors
    page.close()


def test_documents(browser):
    fixture = Fixture()
    page, q, errors = mount(browser, fixture)
    q("#tab-documents").click()
    q(".row").click()
    expect(q("#meta")).to_contain_text("Другой")
    for kind in TYPES:
        q("#tab-documents").click()
        if not q("#kind").is_visible():
            q("#documents summary").click()
        q("#kind").select_option(kind)
        expect(q("#code")).to_have_value(kind + "-002")
        q("#create").click()
        if kind != TYPES[0]:
            q("#discard-yes").click()
        expect(q("#meta")).to_contain_text(kind + "-002")
        q("#missing button").first.click()
        q('[data-field="meta.title"]').fill("Документ " + kind)
        q('[data-field="meta.division_enabled"]').check()
        expect(q("#title")).to_have_text("Документ " + kind)
    assert not errors, errors
    page.close()


def contrast(control, foreground="color"):
    colors = control.evaluate("""(e, key) => {
        const c = getComputedStyle(e);
        return [c[key], c.backgroundColor, getComputedStyle(document.body).backgroundColor];
    }""", foreground)
    fg, bg, surface = [[float(v) for v in re.findall(r"[\d.]+", color)] for color in colors]
    if len(bg) == 4:
        bg = [bg[3] * c + (1 - bg[3]) * base for c, base in zip(bg, surface)]

    def luminance(rgb):
        linear = (v / 12.92 if v <= .04045 else ((v + .055) / 1.055) ** 2.4 for v in (c / 255 for c in rgb))
        return sum(k * v for k, v in zip((.2126, .7152, .0722), linear))

    low, high = sorted((luminance(fg), luminance(bg)))
    return (high + .05) / (low + .05)


def test_keyboard_and_theme(browser):
    for theme in ("light", "dark"):
        fixture = Fixture()
        page, q, errors = mount(browser, fixture, theme=theme)
        section = q('[data-section="4"]')
        for width in (320, 354, 500, 501, 790):
            page.locator("iframe").evaluate("(e,w) => e.width = w", width)
            assert q("body").evaluate("(e,w) => e.scrollWidth <= w && window.innerWidth === w", width)
            assert q('[role="tab"]').evaluate_all("tabs => new Set(tabs.map(t => t.offsetTop)).size === 1")
            expect(q("#tab-viewer")).to_have_accessible_name("Редактирование")
            assert contrast(q("#tab-viewer")) >= 4.5
            assert contrast(q("#body"), "borderTopColor") >= 3
            q("#outline").click()
            section.press("Enter")
            expect(q("#heading")).to_have_text("4 Ссылки")
            expect(q("#workspace")).not_to_have_attribute("inert", "")
            expect(section).to_be_focused()
            assert section.evaluate("e => e.matches(':focus-visible')")
            page.keyboard.press("Tab")
            expect(q('[data-section="4.1"]')).to_be_focused()
            page.keyboard.press("Shift+Tab")
            expect(section).to_be_focused()
            q("#properties").press("Enter")
            expect(q("#metadata")).to_be_visible()
            expect(q("#properties")).to_be_focused()

        q("#tab-viewer").focus()
        for key, panel in (("ArrowRight", "checks"), ("ArrowRight", "documents"),
                           ("ArrowLeft", "checks"), ("Home", "documents"), ("End", "checks"),
                           ("ArrowLeft", "viewer")):
            page.keyboard.press(key)
            tab = q("#tab-" + panel)
            expect(tab).to_have_attribute("aria-selected", "true")
            expect(q("#workspace")).not_to_have_attribute("inert", "")
            expect(tab).to_be_focused()
            expect(q("#" + panel)).to_be_visible()
            expect(q('[role="tab"][tabindex="0"]')).to_have_count(1)

        q("#suggestions").click()
        primary = q("#proposals .primary").first
        page.mouse.move(0, 0)
        assert contrast(primary) >= 4.5
        primary.hover()
        assert contrast(primary) >= 4.5
        page.mouse.down()
        assert contrast(primary) >= 4.5
        page.mouse.move(0, 0)
        page.mouse.up()
        fixture.version = "changed"
        q("#outline").click()
        section.press("Enter")
        expect(q("#conflict")).to_be_visible()
        expect(section).to_be_focused()
        assert not errors, errors
        page.close()


def test_fields(browser):
    fixture = Fixture()
    fixture.title = ""
    page, q, errors = mount(browser, fixture, width=320)
    q("#missing button").press("Enter")
    title = q('[data-field="meta.title"]')
    expect(title).to_be_focused()
    expect(title).to_have_accessible_description("Введите название документа.")
    expect(title).to_have_attribute("aria-invalid", "true")
    assert title.evaluate("e => e.required")
    checkbox = q('[data-field="meta.division_enabled"]')
    assert checkbox.evaluate("e => !e.checked && e.validity.valid && !e.required")
    title.fill("   ")
    expect(title).to_have_attribute("aria-invalid", "true")
    title.fill("Инструкция")
    expect(title).to_have_attribute("aria-invalid", "false")
    expect(q(".field-error:visible")).to_have_count(0)
    expect(q("#missing")).to_be_visible()
    for role in ("author", "reviewer"):
        person = q(f'input[data-revision="{role}"]')
        person.fill("Иванов И.И.")
        assert not person.evaluate("e => e.matches(':placeholder-shown')")
        person.press("Control+a")
        person.press("Backspace")
        expect(person).to_have_value("")
        expect(person).to_have_attribute("placeholder", "ФИО")
        assert person.evaluate("e => e.matches(':placeholder-shown')")
    description = q('textarea[data-revision="description"]')
    lines = "Пункт 4\n\nУточнено основание"
    description.fill(lines)
    q("#outline").click()
    q("#properties").click()
    expect(description).to_have_value(lines)
    expect(title).to_have_attribute("aria-invalid", "false")
    assert not errors, errors
    page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("RDGEN_CHROMIUM"))
        for test in (test_selection, test_editor, test_documents, test_keyboard_and_theme, test_fields):
            test(browser)
            print(test.__name__, "OK")
        browser.close()
