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

    private static void CheckSubsection(BodySection parent)
    {
        Assert.Equal("4", parent.HierarchyPath);
        Assert.Equal("Нормативные ссылки", parent.Title);
        var child = Assert.Single(parent.Children);
        Assert.Equal("4.1", child.HierarchyPath);
        Assert.Equal("Сверка", child.Title);
        Assert.Equal(ChildBody, child.Body);
    }

    private static void CheckPackage(string file)
    {
        using var package = WordprocessingDocument.Open(file, false);
        Assert.Empty(new OpenXmlValidator().Validate(package));
        var main = Assert.IsType<MainDocumentPart>(package.MainDocumentPart);
        var paragraphs = main.Document.Descendants<Paragraph>().Select(p => p.InnerText).ToArray();
        foreach (var expected in new[] { Title, Purpose, Scope, "4.1 Сверка", ChildBody, "Первый выпуск", "Проверяющий стенда" })
        {
            Assert.Single(paragraphs, line => line == expected);
        }

        var header = Assert.Single(main.HeaderParts).Header;
        Assert.Contains("ST-001", header.InnerText);
        Assert.Contains("27.12.2026", header.InnerText);
        Assert.Equal(new[] { "PAGE", "NUMPAGES" }, header.Descendants<FieldCode>().Select(f => f.Text.Trim()));
        Assert.Contains("НЕКОНТРОЛИРУЕМЫМИ", Assert.Single(main.FooterParts).Footer.InnerText);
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
