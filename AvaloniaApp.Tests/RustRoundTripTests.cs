using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using AvaloniaApp.Models;
using AvaloniaApp.Services;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Validation;
using DocumentFormat.OpenXml.Wordprocessing;

namespace AvaloniaApp.Tests;

public sealed class RustRoundTripTests
{
    private const string Title = "Проверка комплекта документации";
    private const string Purpose = "Проверить комплектность перед передачей документации.";
    private const string Scope = "Комплекты проектной документации.";
    private const string ChildBody = "Сверить состав комплекта с ведомостью.";

    [Fact]
    public void DottedH2IsReadAsAChildSection()
    {
        var body = DocumentBodyParser.Parse($"## 4 Нормативные ссылки\n\n## 4.1 Сверка\n\n{ChildBody}\n");
        using var engine = new DocumentChangeEngine(body, new DocumentMetadata());
        CheckSubsection(Assert.Single(body.Sections));
    }

    [RustReleaseFact]
    public async Task ReadRustReleaseAndExportAgainAsync()
    {
        var directory = Environment.GetEnvironmentVariable("RDGEN_RELEASE")
            ?? throw new InvalidOperationException("Set RDGEN_RELEASE to the output of release.json");
        var markdown = await File.ReadAllTextAsync(Path.Combine(directory, "ST-001.md"));
        var (metadata, text) = MarkdownService.Parse(markdown);
        var body = DocumentBodyParser.Parse(text);

        Assert.Equal("ST-001", metadata.DocId);
        Assert.Equal("ST", metadata.DocType);
        Assert.Equal(Title, metadata.Title);
        Assert.Equal("1", metadata.Revision);
        Assert.Equal("27.12.2026", metadata.EffectiveDate);
        Assert.Equal("Автор стенда", metadata.Author);
        Assert.Equal("Утверждающий стенда", metadata.Approver);
        Assert.Equal("TEST-001", metadata.Protocol);
        Assert.Equal(Purpose, body.Purpose);
        Assert.Equal(Scope, body.Scope);
        var term = Assert.Single(body.Terms);
        Assert.Equal("ЛРИ", term.Term);
        Assert.Equal("Лист регистрации изменений", term.Definition);
        var row = Assert.Single(body.ChangeLog);
        Assert.Equal(metadata.Revision, row.Revision);
        Assert.Equal(metadata.EffectiveDate, row.Date);
        Assert.Equal(metadata.Author, row.Author);
        Assert.Equal("Проверяющий стенда", row.Reviewer);
        Assert.Equal("Первый выпуск", row.Description);

        using var engine = new DocumentChangeEngine(body, metadata);
        Assert.Equal(
            new FormsCatalog().GetTemplate("ST").StarterSections.Select(s => s.Title),
            body.Sections.Select(s => s.Title));
        CheckSubsection(body.Sections[0]);
        // The C# writer changes H2 paths into nested headings. Reopen its actual output twice.
        var saved = markdown;
        for (int pass = 0; pass < 2; pass++)
        {
            var (current, source) = MarkdownService.Parse(saved);
            var parsed = DocumentBodyParser.Parse(source);
            using var next = new DocumentChangeEngine(parsed, current);
            CheckSubsection(parsed.Sections[0]);
            Assert.Equal(Purpose, parsed.Purpose);
            Assert.Equal("Первый выпуск", Assert.Single(parsed.ChangeLog).Description);
            saved = MarkdownService.Compose(current, DocumentBodyToMarkdown.Convert(current, parsed));
        }

        Assert.Equal(saved, MarkdownService.Compose(metadata, DocumentBodyToMarkdown.Convert(metadata, body)));
        CheckPackage(Path.Combine(directory, "ST-001.docx"));

        var work = Directory.CreateTempSubdirectory("rdgen-roundtrip-");
        try
        {
            var output = Path.Combine(work.FullName, "reopened.docx");
            await new DocumentExportService().ExportDocxAsync(metadata, body, output);
            CheckPackage(output);
        }
        finally
        {
            work.Delete(recursive: true);
        }
    }

    [RustCliTheory]
    [InlineData("Code")]
    [InlineData("Policy")]
    [InlineData("BP")]
    [InlineData("ST")]
    [InlineData("PM")]
    [InlineData("WM")]
    [InlineData("Basis")]
    public async Task ReleaseReadReexportAndInspectAsync(string kind)
    {
        const string Primary = "Вводное занятие до начала работ";
        const string Recurrent = "Повторная проверка ежегодно";
        const string TableBody = "| Канал | Результат |\n|---|---|\n| AI-07 | Проверено |";
        var id = $"{kind}-009";
        var job = new
        {
            v = 1,
            request_id = id,
            source = new { @new = new { type = kind, doc_id = id } },
            ops = new object[]
            {
                new { op = "set", field = "meta.title", value = Title },
                new { op = "set", field = "meta.approver", value = "Утверждающий стенда" },
                new { op = "set", field = "meta.protocol", value = "TEST-009" },
                new { op = "set", field = "body.purpose", value = Purpose },
                new { op = "set", field = "body.scope", value = Scope },
                new { op = "set", field = "body.primary_training", value = Primary },
                new { op = "set", field = "body.recurrent_training", value = Recurrent },
                new { op = "set", field = "body.parent_document", value = "BASE-001" },
                new { op = "add", field = "body.related_documents", value = "REF-002" },
                new { op = "add", field = "body.terms", value = new { term = "ЛРИ", definition = "Лист регистрации изменений" } },
                new { op = "add", field = "body.sections", parent_id = "s4", value = new { title = "Сверка", body = ChildBody } },
                new { op = "revision.append", value = new { date = "27.12.2026", author = "Автор стенда", reviewer = "Проверяющий стенда", description = "Первый выпуск" } },
                new { op = "add", field = "body.appendices", @ref = "form", value = new { title = "Карта проверки", body = "Контроль ввода" } },
                new { op = "add", field = "body.appendices.tables", parent_id = "form", value = new { title = "Измерения", body = TableBody } },
            },
            output = new { mode = "release", dir = "out/test", formats = new[] { "md", "docx" } },
        };

        var work = Directory.CreateTempSubdirectory("rdgen-types-");
        try
        {
            await File.WriteAllTextAsync(Path.Combine(work.FullName, "job.json"), JsonSerializer.Serialize(job));
            await RunCliAsync(work.FullName, "run", "--request", "job.json");
            var release = Path.Combine(work.FullName, "out", "test", id);
            var (metadata, text) = MarkdownService.Parse(await File.ReadAllTextAsync(release + ".md"));
            var body = DocumentBodyParser.Parse(text);
            using var engine = new DocumentChangeEngine(body, metadata);
            Assert.Equal(kind, metadata.DocType);
            Assert.Equal(id, metadata.DocId);
            Assert.Equal(new FormsCatalog().GetTemplate(kind).StarterSections.Select(s => s.Title), body.Sections.Select(s => s.Title));
            Assert.Equal(ChildBody, Assert.Single(body.Sections[0].Children).Body);
            Assert.Equal(Primary, body.PrimaryTraining);
            Assert.Equal(Recurrent, body.RecurrentTraining);
            Assert.Equal("BASE-001", body.ParentDocument);
            Assert.Equal("REF-002", Assert.Single(body.RelatedDocuments).Value);
            var appendix = Assert.Single(body.Appendices);
            Assert.Equal("Карта проверки", appendix.Title);
            Assert.Equal("Контроль ввода", appendix.Body);
            var table = Assert.Single(appendix.Sections);
            Assert.Equal(1, table.GlobalTableIndex);
            Assert.Equal("Измерения", table.Title);
            Assert.Equal(TableBody, table.Body.ReplaceLineEndings("\n"));

            var output = Path.Combine(work.FullName, "reopened.docx");
            await new DocumentExportService().ExportDocxAsync(metadata, body, output);
            var rust = CheckPackage(release + ".docx", id);
            var original = CheckPackage(output, id);
            foreach (var paragraphs in new[] { rust, original })
            {
                foreach (var expected in new[] { Primary, Recurrent, "BASE-001", "REF-002", "Приложение 1", "Карта проверки", "Контроль ввода", "AI-07", "Проверено" })
                {
                    Assert.Single(paragraphs, line => line == expected);
                }
            }

            CompareParagraphs(kind, rust, original);
            var saved = MarkdownService.Compose(metadata, DocumentBodyToMarkdown.Convert(metadata, body));
            // Opt-in captures contain only this synthetic fixture. Never overwrite an earlier run.
            if (Environment.GetEnvironmentVariable("RDGEN_PAIRS") is { Length: > 0 } destination)
            {
                Assert.True(Path.IsPathFullyQualified(destination));
                foreach (var language in new[] { "rust", "csharp" })
                {
                    var folder = Directory.CreateDirectory(Path.Combine(destination, language)).FullName;
                    File.Copy(language == "rust" ? release + ".docx" : output, Path.Combine(folder, id + ".docx"));
                    var path = Path.Combine(folder, id + ".md");
                    if (language == "rust")
                    {
                        File.Copy(release + ".md", path);
                    }
                    else
                    {
                        await using var target = new FileStream(path, FileMode.CreateNew);
                        await target.WriteAsync(System.Text.Encoding.UTF8.GetBytes(saved));
                    }
                }
            }

            var docs = work.CreateSubdirectory("docs");
            await File.WriteAllTextAsync(Path.Combine(docs.FullName, "saved.md"), saved);
            var read = await RunCliAsync(work.FullName, "inspect", "--input", "docs/saved.md", "--select", "body.primary_training,body.related_documents", "--node", "a1.t1");
            Assert.Equal(kind, read.GetProperty("type").GetString());
            Assert.Equal(Primary, read.GetProperty("fields").GetProperty("body.primary_training").GetString());
            Assert.Equal("REF-002", read.GetProperty("fields").GetProperty("body.related_documents")[0].GetString());
            Assert.Equal("Измерения", read.GetProperty("node").GetProperty("title").GetString());
            Assert.Equal(TableBody, read.GetProperty("node").GetProperty("body").GetString());
        }
        finally
        {
            work.Delete(recursive: true);
        }
    }

    [RustCliTheory]
    [InlineData("Раздел 4 | C:\\new\r\n\r\nИзменение <br> и \\<br>\nОснование")]
    public async Task ReopenMultilineDraftInBothEditorsAsync(string description)
    {
        const string Footer = "Контрольная копия\n\nДля проверки";
        var job = new
        {
            v = 1,
            request_id = "ST-033",
            source = new { @new = new { type = "ST", doc_id = "ST-033" } },
            ops = new object[]
            {
                new { op = "set", field = "meta.footer_text", value = Footer },
                new { op = "revision.append", value = new { date = "29.12.2026", author = "Автор", reviewer = "Проверил", description } },
            },
            output = new { mode = "draft", dir = "out/test", formats = new[] { "md" } },
        };
        var work = Directory.CreateTempSubdirectory("rdgen-multiline-");
        try
        {
            await File.WriteAllTextAsync(Path.Combine(work.FullName, "job.json"), JsonSerializer.Serialize(job));
            await RunCliAsync(work.FullName, "run", "--request", "job.json");
            var file = Path.Combine(work.FullName, "out", "test", "ST-033.md");
            var (metadata, text) = MarkdownService.Parse(await File.ReadAllTextAsync(file));
            var body = DocumentBodyParser.Parse(text);
            using var engine = new DocumentChangeEngine(body, metadata);
            Assert.Equal(description, Assert.Single(body.ChangeLog).Description);
            Assert.Equal(Footer, metadata.FooterText);
            var saved = MarkdownService.Compose(metadata, DocumentBodyToMarkdown.Convert(metadata, body));
            await File.WriteAllTextAsync(Path.Combine(work.CreateSubdirectory("docs").FullName, "saved.md"), saved);
            var read = await RunCliAsync(work.FullName, "inspect", "--input", "docs/saved.md", "--select", "last_revision,meta.footer_text");
            Assert.Equal(description, read.GetProperty("last_revision").GetProperty("description").GetString());
            Assert.Equal(Footer, read.GetProperty("fields").GetProperty("meta.footer_text").GetString());
        }
        finally
        {
            work.Delete(recursive: true);
        }
    }

    [RustCliTheory]
    [InlineData("ST-IMG")]
    public async Task ValidateImagesLinksAndMergedCellsAsync(string id)
    {
        var work = Directory.CreateTempSubdirectory("rdgen-rich-");
        try
        {
            var media = work.CreateSubdirectory("docs").CreateSubdirectory("media");
            foreach (var name in new[] { "rich-release.json", "Burservis_B.png" })
            {
                var parent = name.EndsWith(".png", StringComparison.Ordinal) ? media : work;
                using var input = typeof(RustRoundTripTests).Assembly.GetManifestResourceStream(name)
                    ?? throw new InvalidOperationException(name);
                await using var target = File.Create(Path.Combine(parent.FullName, name));
                await input.CopyToAsync(target);
            }

            await RunCliAsync(work.FullName, "run", "--request", "rich-release.json");
            var directory = Path.Combine(work.FullName, "out", id + "-r1");
            var file = Path.Combine(directory, id + ".docx");
            using var package = WordprocessingDocument.Open(file, false);
            Assert.Empty(new OpenXmlValidator().Validate(package));
            var main = Assert.IsType<MainDocumentPart>(package.MainDocumentPart);
            var drawings = main.Document.Descendants<Drawing>().ToList();
            Assert.Equal(2, drawings.Count);
            var image = Assert.Single(main.ImageParts);
            using var bytes = new MemoryStream();
            using var stream = image.GetStream();
            await stream.CopyToAsync(bytes);
            Assert.Equal(await File.ReadAllBytesAsync(Path.Combine(media.FullName, "Burservis_B.png")), bytes.ToArray());
            Assert.Equal(await File.ReadAllBytesAsync(Path.Combine(directory, "media", "Burservis_B.png")), bytes.ToArray());
            Assert.Contains(main.Document.Descendants<GridSpan>(), span => span.Val?.Value == 2);
            Assert.Contains(main.Document.Descendants<VerticalMerge>(), m => m.Val?.Value == MergedCellValues.Restart);
            Assert.Contains(main.Document.Descendants<VerticalMerge>(), m => m.Val is null || m.Val.Value == MergedCellValues.Continue);
            Assert.Contains(main.HyperlinkRelationships, link => link.Uri.Query == "?x=3&y=4");
            Assert.Contains(main.HyperlinkRelationships, link => link.Uri.AbsolutePath == "/b");
        }
        finally
        {
            work.Delete(recursive: true);
        }
    }

    [WindowsDesktopFact]
    public async Task NativeRuneWindowStartsRespondsAndClosesAsync()
    {
        var bin = Environment.GetEnvironmentVariable("RDGEN_BIN") ?? throw new InvalidOperationException("Set RDGEN_BIN");
        var desktop = Path.Combine(Path.GetDirectoryName(bin)!, "rdgen-desktop.exe");
        Assert.True(File.Exists(desktop), desktop);
        var work = Directory.CreateTempSubdirectory("rdgen-window-");
        try
        {
            var settings = new ProcessStartInfo(desktop)
            {
                WorkingDirectory = work.FullName,
                UseShellExecute = false,
            };
            settings.Environment["RUNE_CPU_FIRST"] = "only";
            settings.Environment.Remove("RDGEN_GALLERY");
            var clock = Stopwatch.StartNew();
            using var child = Process.Start(settings) ?? throw new InvalidOperationException("Cannot launch Rune");
            try
            {
                // Rune also creates a visible, cloaked event target. Process.MainWindowHandle
                // can pick that helper before the actual editor exists.
                var window = IntPtr.Zero;
                var titles = new HashSet<string>();
                while (!child.HasExited && clock.Elapsed < TimeSpan.FromSeconds(45))
                {
                    window = EditorWindow.Find(child.Id, titles);
                    if (window != IntPtr.Zero)
                    {
                        break;
                    }

                    await Task.Delay(50);
                }

                Assert.False(child.HasExited, "The desktop process exited before it created a window");
                Assert.True(window != IntPtr.Zero, $"Editor window not found. Observed {string.Join(", ", titles)}");
                var handleMs = clock.ElapsedMilliseconds;
                Assert.True(EditorWindow.Responds(window), "The editor did not process WM_NULL");
                await Task.Delay(500);
                var vault = Path.Combine(work.FullName, "docs");
                var documents = Path.Combine(vault, "documents.base");
                while (!File.Exists(documents) && !child.HasExited && clock.Elapsed < TimeSpan.FromSeconds(45))
                {
                    await Task.Delay(50);
                }

                child.Refresh();
                Assert.Equal(window, EditorWindow.Find(child.Id, titles));
                Assert.True(EditorWindow.Responds(window), "The editor stopped responding");
                var measurement = new
                {
                    windowHandleMs = handleMs,
                    sampleMs = clock.ElapsedMilliseconds,
                    workingSetBytes = child.WorkingSet64,
                    peakWorkingSetBytes = child.PeakWorkingSet64,
                    cpuRenderer = true,
                };
                Assert.True(EditorWindow.Close(window), "Cannot request WM_CLOSE on the editor");
                await child.WaitForExitAsync().WaitAsync(TimeSpan.FromSeconds(20));
                Assert.Equal(0, child.ExitCode);
                Assert.True(File.Exists(Path.Combine(work.FullName, "template.db")));
                Assert.True(File.Exists(Path.Combine(work.FullName, ".rdgen-state", "recovery.db")));
                Assert.True(File.Exists(documents));
                Assert.True(File.Exists(Path.Combine(vault, "_справочники", "типы_документов.base")));
                Assert.True(File.Exists(Path.Combine(vault, "_справочники", "подразделения.base")));
                Assert.Equal(113, Directory.EnumerateFiles(vault, "*", SearchOption.AllDirectories).Count());
                // Only attach evidence to the disposable release generated by the Windows job.
                if (Environment.GetEnvironmentVariable("GITHUB_ACTIONS") == "true"
                    && Environment.GetEnvironmentVariable("RDGEN_RELEASE") is { Length: > 0 } release)
                {
                    await using var sample = File.Open(Path.Combine(release, "native-window.json"), FileMode.CreateNew);
                    await JsonSerializer.SerializeAsync(sample, measurement);
                }
            }
            finally
            {
                if (!child.HasExited)
                {
                    child.Kill(entireProcessTree: true);
                    await child.WaitForExitAsync();
                }
            }
        }
        finally
        {
            work.Delete(recursive: true);
        }
    }

    private static class EditorWindow
    {
        private delegate bool WindowVisitor(IntPtr handle, IntPtr state);

        public static IntPtr Find(int processId, HashSet<string> titles)
        {
            var result = IntPtr.Zero;
            EnumWindows(
                (handle, _) =>
                {
                    GetWindowThreadProcessId(handle, out var owner);
                    if (owner == processId && IsWindowVisible(handle))
                    {
                        var title = new StringBuilder(512);
                        GetWindowTextW(handle, title, title.Capacity);
                        var value = title.ToString();
                        titles.Add(value);
                        if (value.Contains("Генератор документации", StringComparison.Ordinal))
                        {
                            result = handle;
                            return false;
                        }
                    }

                    return true;
                },
                IntPtr.Zero);
            return result;
        }

        public static bool Responds(IntPtr handle) =>
            SendMessageTimeoutW(handle, 0, IntPtr.Zero, IntPtr.Zero, 2, 10000, out _) != IntPtr.Zero;

        public static bool Close(IntPtr handle) =>
            PostMessageW(handle, 0x0010, IntPtr.Zero, IntPtr.Zero);

        [DllImport("user32.dll", ExactSpelling = true)]
        private static extern bool EnumWindows(WindowVisitor visitor, IntPtr state);

        [DllImport("user32.dll", ExactSpelling = true)]
        private static extern uint GetWindowThreadProcessId(IntPtr handle, out uint processId);

        [DllImport("user32.dll", ExactSpelling = true)]
        private static extern bool IsWindowVisible(IntPtr handle);

        [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
        private static extern int GetWindowTextW(IntPtr handle, StringBuilder title, int capacity);

        [DllImport("user32.dll", ExactSpelling = true)]
        private static extern IntPtr SendMessageTimeoutW(
            IntPtr handle, uint message, IntPtr wParam, IntPtr lParam, uint flags, uint timeout, out UIntPtr result);

        [DllImport("user32.dll", ExactSpelling = true)]
        private static extern bool PostMessageW(IntPtr handle, uint message, IntPtr wParam, IntPtr lParam);
    }

    private sealed class WindowsDesktopFactAttribute : FactAttribute
    {
        public WindowsDesktopFactAttribute()
        {
            if (!OperatingSystem.IsWindows() || string.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable("RDGEN_BIN")))
            {
                Skip = "Requires the Windows directory with both native executables.";
            }
        }
    }

    private static void CompareParagraphs(string kind, string[] rust, string[] original)
    {
        // C# dispatches exact block types. It currently skips FencedCodeBlock
        // and leaves task list markers blank. Keep both in the Rust release.
        if (kind == "PM")
        {
            var graph = Assert.Single(rust, p => p.StartsWith("graph TD", StringComparison.Ordinal));
            Assert.Contains("Старт", graph);
            Assert.Contains("Финиш", graph);
            if (!original.Contains(graph))
            {
                rust = rust.Where(p => p != graph).ToArray();
            }
        }
        else if (kind == "WM")
        {
            Assert.Equal(2, rust.Count(p => p == "☐ "));
            Assert.Equal(rust.Length, original.Length);
            for (var i = 0; i < rust.Length; i++)
            {
                if (rust[i] == "☐ " && original[i].Length == 0)
                {
                    rust[i] = string.Empty;
                }
            }
        }

        Assert.Equal(original, rust);
    }

    internal static async Task<JsonElement> RunCliAsync(string directory, params string[] arguments)
    {
        var bin = Environment.GetEnvironmentVariable("RDGEN_BIN") ?? throw new InvalidOperationException("Set RDGEN_BIN");
        Assert.True(Path.IsPathFullyQualified(bin));
        var settings = new ProcessStartInfo(bin)
        {
            WorkingDirectory = directory,
            UseShellExecute = false,
            RedirectStandardOutput = true,
            StandardOutputEncoding = System.Text.Encoding.UTF8,
        };
        foreach (var arg in arguments)
        {
            settings.ArgumentList.Add(arg);
        }

        using var child = Process.Start(settings) ?? throw new InvalidOperationException("Failed to start rdgen");
        var result = await child.StandardOutput.ReadToEndAsync();
        await child.WaitForExitAsync();
        Assert.True(child.ExitCode == 0, result);
        var reply = JsonSerializer.Deserialize<JsonElement>(result);
        Assert.True(reply.GetProperty("ok").GetBoolean(), result);
        return reply;
    }

    internal sealed class RustCliTheoryAttribute : TheoryAttribute
    {
        public RustCliTheoryAttribute()
        {
            if (string.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable("RDGEN_BIN")))
            {
                Skip = "Set RDGEN_BIN to the absolute path of rdgen.";
            }
        }
    }

    private static void CheckSubsection(BodySection parent)
    {
        Assert.Equal("4", parent.HierarchyPath);
        Assert.Equal("Нормативные ссылки", parent.Title);
        var child = Assert.Single(parent.Children);
        Assert.Equal("4.1", child.HierarchyPath);
        Assert.Equal("Сверка", child.Title);
        Assert.Equal(ChildBody, child.Body);
    }

    private static string[] CheckPackage(string file, string id = "ST-001")
    {
        using var package = WordprocessingDocument.Open(file, false);
        Assert.Empty(new OpenXmlValidator().Validate(package));
        var main = Assert.IsType<MainDocumentPart>(package.MainDocumentPart);
        // Compare all visible w:t runs in order. TOC instruction flags vary in order.
        var paragraphs = main.Document.Descendants<Paragraph>()
            .Select(p => string.Concat(p.Descendants<Text>().Select(t => t.Text)))
            .ToArray();
        foreach (var expected in new[] { Title, Purpose, Scope, "4.1 Сверка", ChildBody, "Первый выпуск", "Проверяющий стенда" })
        {
            Assert.Single(paragraphs, line => line == expected);
        }

        var header = Assert.Single(main.HeaderParts).Header;
        Assert.Contains(id, header.InnerText);
        Assert.Contains("27.12.2026", header.InnerText);
        Assert.Equal(new[] { "PAGE", "NUMPAGES" }, header.Descendants<FieldCode>().Select(f => f.Text.Trim()));
        Assert.Contains("НЕКОНТРОЛИРУЕМЫМИ", Assert.Single(main.FooterParts).Footer.InnerText);
        return paragraphs;
    }

    private sealed class RustReleaseFactAttribute : FactAttribute
    {
        public RustReleaseFactAttribute()
        {
            if (string.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable("RDGEN_RELEASE")))
            {
                Skip = "Set RDGEN_RELEASE to the directory published by rdgen with Migration/fixtures/release.json.";
            }
        }
    }
}
