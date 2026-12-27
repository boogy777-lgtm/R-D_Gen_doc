using System.Text.Encodings.Web;
using System.Text.Json;
using AvaloniaApp.Models;
using AvaloniaApp.Services;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Validation;

namespace AvaloniaApp.Tests;

public sealed class MigrationReferenceTests
{
    private static readonly JsonSerializerOptions Options = new()
    {
        WriteIndented = true,
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
    };

    [Fact]
    public async Task CaptureReferenceAsync()
    {
        var forms = new FormsCatalog();
        string[] types = ["Code", "Policy", "BP", "ST", "PM", "WM", "Basis"];
        var st = forms.GetTemplate("ST");
        var metadata = new DocumentMetadata
        {
            DocId = "ST-001",
            DocType = "ST",
            Title = "Проверка комплекта документации",
            Author = "Автор стенда",
            EffectiveDate = "27.12.2026",
            Approver = "Утверждающий стенда",
            Protocol = "TEST-001",
        };
        var body = new DocumentBody { Sections = [.. st.StarterSections] };
        using var engine = new DocumentChangeEngine(body, metadata);
        engine.SetPurpose("Проверить комплектность перед передачей документации.");
        engine.SetScope("Комплекты проектной документации.");
        engine.ReplaceTerms([new TermPair { Term = "ЛРИ", Definition = "Лист регистрации изменений" }]);
        engine.AddSection(body.Sections[0]);
        var child = Assert.Single(body.Sections[0].Children);
        child.Title = "Сверка";
        child.Body = "Сверить состав комплекта с ведомостью.";
        engine.AddChangeLogRow(autoIncrementRevision: true);
        var row = Assert.Single(body.ChangeLog);
        row.Date = metadata.EffectiveDate;
        row.Reviewer = "Проверяющий стенда";
        row.Description = "Первый выпуск";
        Assert.Equal("4.1", child.HierarchyPath);
        Assert.Equal("1", row.Revision);
        var markdown = MarkdownService.Compose(metadata, DocumentBodyToMarkdown.Convert(metadata, body, st));
        var (parsed, text) = MarkdownService.Parse(markdown);
        var reopened = DocumentBodyParser.Parse(text);
        Assert.Equal(metadata.DocId, parsed.DocId);
        Assert.Equal(body.Purpose, reopened.Purpose);
        Assert.Equal(row.Description, Assert.Single(reopened.ChangeLog).Description);
        var snapshot = new
        {
            Types = types.ToDictionary(t => t, t => forms.GetTemplate(t).StarterSections
                .Select(s => new { s.Title, s.Body })),
            Metadata = new MetadataCatalog().All.Select(f => new
            {
                f.Key, Permission = f.Permission.ToString(), f.IsBool, f.Placeholder, f.TemplateDefault,
            }),
            Fields = st.AllDescriptors().Select(f => new
            {
                f.Key, f.IsRequired, f.IsEditable, Permission = f.Permission.ToString(), f.Placeholder,
            }),
            Before = new { metadata.DocId, metadata.Title, body.Purpose, body.Scope, child.HierarchyPath, ChildTitle = child.Title, child.Body, row.Revision, row.Date },
            Reopened = new
            {
                Children = reopened.Sections[0].Children.Count,
                ParentText = reopened.Sections[0].Body,
                Section21 = DocumentBodyParser.Parse("## 21 Контроль\n").Sections.Count,
                AfterLog = DocumentBodyParser.Parse(text + "\n## Приложение 1\n\nТекст\n").Appendices.Count,
            },
        };

        // A pristine checkout never writes reference data. Only an explicit test directory is used.
        if (Environment.GetEnvironmentVariable("RDGEN_CAPTURE") is { Length: > 0 } directory)
        {
            Directory.CreateDirectory(directory);
            await File.WriteAllTextAsync(Path.Combine(directory, "ST-001.md"), markdown.ReplaceLineEndings("\n"));
            await File.WriteAllTextAsync(
                Path.Combine(directory, "contract.json"),
                JsonSerializer.Serialize(snapshot, Options).ReplaceLineEndings("\n") + "\n");
            var file = Path.Combine(directory, "ST-001.docx");
            await new DocumentExportService().ExportDocxAsync(metadata, body, file);
            using var package = WordprocessingDocument.Open(file, false);
            Assert.Empty(new OpenXmlValidator().Validate(package));
        }
    }
}
