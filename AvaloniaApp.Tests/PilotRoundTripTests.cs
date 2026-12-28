using AvaloniaApp.Services;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Validation;

namespace AvaloniaApp.Tests;

public sealed class PilotRoundTripTests
{
    private const string Title = "Проверка комплекта документации";
    private const string ChildBody = "Сверить состав комплекта с ведомостью.";

    [PilotTheory]
    [InlineData("Code", "gui")]
    [InlineData("Code", "cli")]
    [InlineData("Policy", "gui")]
    [InlineData("Policy", "cli")]
    [InlineData("BP", "gui")]
    [InlineData("BP", "cli")]
    [InlineData("ST", "gui")]
    [InlineData("ST", "cli")]
    [InlineData("PM", "gui")]
    [InlineData("PM", "cli")]
    [InlineData("WM", "gui")]
    [InlineData("WM", "cli")]
    [InlineData("Basis", "gui")]
    [InlineData("Basis", "cli")]
    public async Task ValidatePackageResaveMarkdownAndReadBackAsync(string kind, string client)
    {
        var root = Environment.GetEnvironmentVariable("RDGEN_ACCEPTANCE")
            ?? throw new InvalidOperationException("Set RDGEN_ACCEPTANCE to the Rune acceptance results.");
        Assert.True(Path.IsPathFullyQualified(root));
        var id = $"{kind}-001";
        var source = Path.Combine(root, kind, client, id);

        using (var document = WordprocessingDocument.Open(source + ".docx", false))
        {
            Assert.Empty(new OpenXmlValidator().Validate(document));
            var main = Assert.IsType<MainDocumentPart>(document.MainDocumentPart);
            Assert.Contains(id, Assert.Single(main.HeaderParts).Header.InnerText);
            Assert.Contains(Title, main.Document.InnerText);
            Assert.Contains(ChildBody, main.Document.InnerText);
        }

        var (metadata, text) = MarkdownService.Parse(await File.ReadAllTextAsync(source + ".md"));
        var body = DocumentBodyParser.Parse(text);
        using var engine = new DocumentChangeEngine(body, metadata);
        Assert.Equal(kind, metadata.DocType);
        Assert.Equal(id, metadata.DocId);
        Assert.Equal(Title, metadata.Title);
        Assert.Equal("1", metadata.Revision);
        Assert.Equal(ChildBody, Assert.Single(body.Sections[0].Children).Body);
        Assert.Equal("ЛРИ", Assert.Single(body.Terms).Term);
        Assert.Equal("Первый выпуск", Assert.Single(body.ChangeLog).Description);

        var work = Directory.CreateTempSubdirectory("rdgen-pilot-resave-");
        try
        {
            var docs = work.CreateSubdirectory("docs");
            var saved = MarkdownService.Compose(metadata, DocumentBodyToMarkdown.Convert(metadata, body));
            await File.WriteAllTextAsync(Path.Combine(docs.FullName, id + ".md"), saved);
            var result = await RustRoundTripTests.RunCliAsync(
                work.FullName,
                "inspect",
                "--input",
                $"docs/{id}.md",
                "--select",
                "meta.title,body.purpose,body.scope",
                "--node",
                "s4.1",
                "--json");
            Assert.Equal(1, result.GetProperty("v").GetInt32());
            Assert.Equal(id, result.GetProperty("doc_id").GetString());
            Assert.Equal(kind, result.GetProperty("type").GetString());
            Assert.Equal(metadata.Revision, result.GetProperty("revision").GetString());
            var fields = result.GetProperty("fields");
            Assert.Equal(Title, fields.GetProperty("meta.title").GetString());
            Assert.Equal(body.Purpose, fields.GetProperty("body.purpose").GetString());
            Assert.Equal(body.Scope, fields.GetProperty("body.scope").GetString());
            Assert.Equal(ChildBody, result.GetProperty("node").GetProperty("body").GetString());
        }
        finally
        {
            work.Delete(recursive: true);
        }
    }

    private sealed class PilotTheoryAttribute : TheoryAttribute
    {
        public PilotTheoryAttribute()
        {
            if (string.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable("RDGEN_BIN"))
                || string.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable("RDGEN_ACCEPTANCE")))
            {
                Skip = "Set RDGEN_BIN and RDGEN_ACCEPTANCE after running rune_cli_seven_forms.";
            }
        }
    }
}
