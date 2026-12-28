using System.Text.Json;
using AvaloniaApp.Models;
using AvaloniaApp.Services;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Validation;
using DocumentFormat.OpenXml.Wordprocessing;
using static AvaloniaApp.Tests.RustRoundTripTests;

namespace AvaloniaApp.Tests;

public sealed class CorpusRoundTripTests
{
    private const string Table = "| Канал | Результат |\n|---|---|\n| AI-07 | Проверено |";
    private const string Logo = "Burservis_B.png";
    private const string Selection = "meta.title,meta.author,meta.effective_date,meta.protocol,body.purpose,body.scope," +
        "body.primary_training,body.recurrent_training,body.parent_document,body.related_documents,body.terms," +
        "body.change_log,body.appendices,body.sections";

    public static IEnumerable<object[]> Cases()
    {
        foreach (var kind in new[] { "Code", "Policy", "BP", "ST", "PM", "WM", "Basis" })
        {
            foreach (var scenario in new[] { "minimal", "full", "empty", "appendices", "media", "history", "large", "resaved" })
            {
                yield return [kind, scenario];
            }
        }
    }

    [RustCliTheory]
    [MemberData(nameof(Cases))]
    public async Task CompareAndReopenAsync(string kind, string scenario)
    {
        var work = Directory.CreateTempSubdirectory("rdgen-corpus-");
        try
        {
            var id = $"{kind}-009";
            var root = work.FullName;
            var docs = work.CreateSubdirectory("docs").FullName;
            var ops = new List<object>();
            object source;
            if (scenario == "resaved")
            {
                source = await CreateOriginalAsync(root, kind, id);
                ops.AddRange([
                    Set("meta.title", "Проверка после переноса"),
                    new { op = "add", field = "body.sections", parent_id = "s4", @ref = "part", value = new { title = "Сверка", body = "Передача" } },
                    new { op = "add", field = "body.sections", parent_id = "part", value = new { title = "Этап", body = "Пуск" } },
                    new { op = "move", id = "part", direction = "up" },
                    new { op = "edit", id = "a1", value = new { title = "Протокол измерения" } },
                    new { op = "edit", id = "a1.t1", value = new { body = Table } },
                    new { op = "add", field = "body.appendices.tables", parent_id = "a1", value = new { title = "Поверка", body = "Принято" } },
                    Revision(2),
                ]);
            }
            else
            {
                source = new { @new = new { type = kind, doc_id = id } };
                await PopulateAsync(work, kind, scenario, ops);
            }

            var job = new
            {
                v = 1,
                request_id = id,
                source,
                ops,
                output = new { mode = "release", dir = "out/test", formats = new[] { "md", "docx" } },
            };
            await File.WriteAllTextAsync(Path.Combine(root, "job.json"), JsonSerializer.Serialize(job));
            await RunCliAsync(root, "run", "--request", "job.json");
            var rust = Path.Combine(root, "out", "test", id);
            var original = Path.Combine(docs, id);
            var (meta, text) = MarkdownService.Parse(await File.ReadAllTextAsync(rust + ".md"));
            var body = DocumentBodyParser.Parse(text);
            using var engine = new DocumentChangeEngine(body, meta);
            Assert.Equal(kind, meta.DocType);
            Assert.Equal(id, meta.DocId);
            Assert.Equal(scenario == "history" ? 3 : scenario == "resaved" ? 2 : 1, body.ChangeLog.Count);
            Assert.Equal(meta.Revision, body.ChangeLog[^1].Revision);
            Assert.Equal(meta.Author, body.ChangeLog[^1].Author);
            Assert.Equal("Автор 1", body.ChangeLog[0].Author);
            VerifyScenario(scenario, meta, body);

            await new MarkdownFileService().SaveAsync(original + ".md", meta, body);
            await new DocumentExportService().ExportDocxAsync(meta, body, original + ".docx");
            foreach (var path in new[] { rust, original })
            {
                using var package = WordprocessingDocument.Open(path + ".docx", false);
                Assert.Empty(new OpenXmlValidator().Validate(package));
                var main = Assert.IsType<MainDocumentPart>(package.MainDocumentPart);
                Assert.Contains(meta.Title, main.Document.InnerText);
                Assert.Contains(id, Assert.Single(main.HeaderParts).Header.InnerText);
                if (scenario == "media" && path == rust)
                {
                    Assert.NotEmpty(main.Document.Descendants<Drawing>());
                    Assert.Equal(
                        await File.ReadAllBytesAsync(Path.Combine(docs, "media", Logo)),
                        await File.ReadAllBytesAsync(Path.Combine(root, "out", "test", "media", Logo)));
                }
            }

            // Compare the actual CLI model after a C# save, including ordering, hierarchy and log rows.
            var before = await InspectAsync(root, $"out/test/{id}.md", scenario);
            var after = await InspectAsync(root, $"docs/{id}.md", scenario);
            Assert.Equal(before.GetProperty("sections").ToString(), after.GetProperty("sections").ToString());
            Assert.Equal(before.GetProperty("node").ToString(), after.GetProperty("node").ToString());
            foreach (var field in before.GetProperty("fields").EnumerateObject())
            {
                var reread = after.GetProperty("fields").GetProperty(field.Name);
                if (scenario is "minimal" or "empty" && field.Name is ("body.primary_training" or "body.recurrent_training"
                    or "body.parent_document" or "body.terms" or "body.related_documents" or "body.appendices"))
                {
                    // C# inserts training examples into these six empty fields. No user text may be discarded.
                    Assert.Contains(field.Value.ToString(), new[] { string.Empty, "[]" });
                    Assert.NotEqual(field.Value.ToString(), reread.ToString());
                }
                else
                {
                    Assert.Equal(field.Value.ToString(), reread.ToString());
                }
            }

            Capture(scenario, id, rust, original);
        }
        finally
        {
            work.Delete(recursive: true);
        }
    }

    private static Task<JsonElement> InspectAsync(string root, string file, string scenario)
    {
        var node = scenario switch { "large" => "s4.160", "resaved" => "s4.1.1", _ => "s4" };
        return RunCliAsync(root, "inspect", "--input", file, "--select", Selection, "--limit", "200", "--node", node);
    }

    private static object Set(string field, object value) => new { op = "set", field, value };

    private static object Revision(int number) => new
    {
        op = "revision.append",
        value = new { date = $"2{number}.12.2026", author = $"Автор {number}", reviewer = "Проверяющий", description = $"Выпуск {number}" },
    };

    private static async Task<object> CreateOriginalAsync(string root, string kind, string id)
    {
        // The Avalonia header and the starter log use different date formats.
        var meta = new DocumentMetadata
        {
            DocType = kind, DocId = id, Title = "До переноса", Author = "Автор 1", Approver = "Руководитель",
            Protocol = "Р-01", EffectiveDate = "2026-12-21", Revision = "1",
        };
        var body = new DocumentBody
        {
            Sections = [.. new FormsCatalog().GetTemplate(kind).StarterSections],
            Purpose = "Контроль ввода", Scope = "Стенд", PrimaryTraining = "Вводное", RecurrentTraining = "Ежегодно",
            RelatedDocuments = [new() { Value = "REF-002" }], ParentDocument = "BASE-001",
            Terms = [new() { Term = "КИП", Definition = "Контрольно-измерительные приборы" }],
            ChangeLog = [new() { Date = "21.12.2026", Revision = "1", Author = meta.Author, Reviewer = "Проверяющий", Description = "Выпуск 1" }],
        };
        using var engine = new DocumentChangeEngine(body, meta);
        engine.AddAppendix();
        body.Appendices[0].Title = "Протокол";
        body.Appendices[0].Body = "Стенд";
        body.Appendices[0].Sections[0].Title = "Замеры";
        body.Appendices[0].Sections[0].Body = "До измерения";
        engine.AddSection(body.Sections[0]);
        body.Sections[0].Children[0].Title = "Сохранённый узел";
        body.Sections[0].Children[0].Body = "Текст исходника";
        const string Input = "docs/original.md";
        await new MarkdownFileService().SaveAsync(Path.Combine(root, Input), meta, body);
        var read = await RunCliAsync(root, "inspect", "--input", Input, "--select", "meta.title,meta.effective_date,last_revision,missing", "--node", "a1.t1");
        Assert.Equal("До переноса", read.GetProperty("fields").GetProperty("meta.title").GetString());
        Assert.Equal("2026-12-21", read.GetProperty("fields").GetProperty("meta.effective_date").GetString());
        Assert.Equal("21.12.2026", read.GetProperty("last_revision").GetProperty("date").GetString());
        Assert.DoesNotContain("body.change_log", read.GetProperty("missing").EnumerateArray().Select(field => field.GetString()));
        Assert.Equal("До измерения", read.GetProperty("node").GetProperty("body").GetString());
        return new { file = Input, if_match = read.GetProperty("etag").GetString() };
    }

    private static async Task PopulateAsync(DirectoryInfo work, string kind, string scenario, List<object> ops)
    {
        ops.AddRange([
            Set("meta.title", $"Проверка комплекта {kind}"), Set("meta.approver", "Руководитель"), Set("meta.protocol", "Р-01"),
            Set("body.purpose", "Контроль ввода"), Set("body.scope", "Стенд"),
            new { op = "edit", id = "s4", value = new { body = "Сверить состав комплекта." } },
            Revision(1),
        ]);
        if (scenario == "minimal")
        {
            for (int i = new FormsCatalog().GetTemplate(kind).StarterSections.Count(); i > 1; i--)
            {
                ops.Add(new { op = "remove", id = $"s{i + 3}" });
            }

            return;
        }

        if (scenario == "empty")
        {
            return;
        }

        ops.AddRange([
            Set("body.primary_training", "Вводное"), Set("body.recurrent_training", "Ежегодно"), Set("body.parent_document", "BASE-001"),
            new { op = "add", field = "body.related_documents", value = "REF-002" },
            new { op = "add", field = "body.terms", value = new { term = "ЛРИ", definition = "Лист регистрации изменений" } },
            new { op = "add", field = "body.appendices", value = new { title = "Протокол", body = "Измерения", tables = new[] { new { title = "Проверки", body = Table } } } },
        ]);
        switch (scenario)
        {
            case "full":
                foreach (var (key, value) in new[] { ("division", "SD"), ("discipline", "PRO"), ("index", "А"), ("language", "Rus") })
                {
                    ops.Add(Set($"meta.{key}_enabled", true));
                    ops.Add(Set($"meta.{key}_code", value));
                }

                ops.Add(Set("meta.department", "Разработка"));
                ops.Add(Set("meta.owner", "Руководитель проекта"));
                ops.Add(Set("meta.footer_text", "Экземпляр стенда"));
                ops.Add(new { op = "extra.set", field = "extra.tags", value = new[] { "испытания", "архив" } });
                var count = new FormsCatalog().GetTemplate(kind).StarterSections.Count();
                for (int i = 0; i < count; i++)
                {
                    ops.Add(new { op = "edit", id = $"s{i + 4}", value = new { body = $"Сверить пункт {i + 4}." } });
                }

                break;
            case "appendices":
                for (int i = 2; i <= 3; i++)
                {
                    ops.Add(new
                    {
                        op = "add",
                        field = "body.appendices",
                        value = new { title = $"Лист {i}", body = $"Замеры {i}", tables = new[] { new { title = "Каналы", body = Table }, new { title = "Выходы", body = Table.Replace("AI", "DO") } } },
                    });
                }

                break;
            case "media":
                var media = work.CreateSubdirectory("docs").CreateSubdirectory("media");
                using (var stream = typeof(CorpusRoundTripTests).Assembly.GetManifestResourceStream(Logo) ?? throw new InvalidOperationException(Logo))
                {
                    await using var target = File.Create(Path.Combine(media.FullName, Logo));
                    await stream.CopyToAsync(target);
                }

                var text = $"![Логотип](media/{Logo})\n\n[Реестр](https://example.org/a)\n\n{Table}";
                ops.Add(new { op = "edit", id = "s4", value = new { body = text } });
                break;
            case "history":
                ops.Add(Revision(2));
                ops.Add(Revision(3));
                break;
            case "large":
                for (int i = 1; i <= 160; i++)
                {
                    ops.Add(new { op = "add", field = "body.sections", parent_id = "s4", value = new { title = $"Канал {i}", body = $"Проверка канала AI-{i}." } });
                }

                break;
        }
    }

    private static void VerifyScenario(string scenario, DocumentMetadata meta, DocumentBody body)
    {
        switch (scenario)
        {
            case "minimal":
                Assert.Single(body.Sections);
                break;
            case "full":
                Assert.True(meta.DivisionEnabled && meta.DisciplineEnabled && meta.IndexEnabled && meta.LanguageEnabled);
                Assert.Equal("Rus", meta.LanguageCode);
                Assert.Contains("tags", meta.ExtraYaml.Keys);
                Assert.All(body.Sections, section => Assert.StartsWith("Сверить пункт", section.Body));
                break;
            case "appendices":
                Assert.Equal(3, body.Appendices.Count);
                Assert.Equal(5, body.Appendices[2].Sections[1].GlobalTableIndex);
                break;
            case "large":
                Assert.Equal(160, body.Sections[0].Children.Count);
                Assert.Equal("Проверка канала AI-160.", body.Sections[0].Children[^1].Body);
                break;
            case "resaved":
                Assert.Equal("Проверка после переноса", meta.Title);
                Assert.Equal("21.12.2026", body.ChangeLog[0].Date);
                Assert.Equal("Пуск", body.Sections[0].Children[0].Children[0].Body);
                Assert.Equal("Текст исходника", body.Sections[0].Children[1].Body);
                var appendix = Assert.Single(body.Appendices);
                Assert.Equal("Протокол измерения", appendix.Title);
                Assert.Equal(Table, appendix.Sections[0].Body.ReplaceLineEndings("\n"));
                Assert.Equal("Поверка", appendix.Sections[1].Title);
                break;
        }
    }

    private static void Capture(string scenario, string id, string rust, string original)
    {
        if (Environment.GetEnvironmentVariable("RDGEN_CORPUS") is not { Length: > 0 } destination)
        {
            return;
        }

        Assert.True(Path.IsPathFullyQualified(destination));
        foreach (var (name, source) in new[] { ("rust", rust), ("csharp", original) })
        {
            var folder = Directory.CreateDirectory(Path.Combine(destination, scenario, name));
            foreach (var extension in new[] { ".md", ".docx" })
            {
                File.Copy(source + extension, Path.Combine(folder.FullName, id + extension));
            }

            if (scenario == "media")
            {
                var media = folder.CreateSubdirectory("media");
                var target = Path.Combine(media.FullName, Logo);
                var input = Path.Combine(Path.GetDirectoryName(source)!, "media", Logo);
                if (File.Exists(target))
                {
                    Assert.Equal(File.ReadAllBytes(input), File.ReadAllBytes(target));
                }
                else
                {
                    File.Copy(input, target);
                }
            }
        }
    }
}
