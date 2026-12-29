using AvaloniaApp.Models;
using AvaloniaApp.Services;

namespace AvaloniaApp.Tests;

public sealed class MarkdownCompatibilityTests
{
    [Fact]
    public void KeepMultilineRevisionAndFooterAcrossRepeatedSaves()
    {
        const string Row = @"| 29.12.2026 | 2 | Иванов | Петров | Первая\<cr>\<br>\<br>Путь C:\\new \| <br> \\<br>\<cr>Конец |";
        const string Description = "Первая\r\n\nПуть C:\\new | <br> \\<br>\rКонец";
        const string Footer = "Контрольная копия\n\nДля проверки";
        var source = $$"""
            ---
            doc_id: ST-001
            doc_type: ST
            footer_text: "Контрольная копия\n\nДля проверки"
            ---
            ## Лист регистрации изменений

            | Дата ред. | Номер ред. | Разработал | Проверил | Краткое описание изменений |
            | :--- | :--- | :--- | :--- | :--- |
            | 28.12.2026 | 1 | Иванов | Петров | C:\new <br> |
            {{Row}}
            """;

        for (int pass = 0; pass < 3; pass++)
        {
            var (metadata, text) = MarkdownService.Parse(source);
            var body = DocumentBodyParser.Parse(text);
            Assert.Equal(Footer, metadata.FooterText.ReplaceLineEndings("\n"));
            Assert.Equal(2, body.ChangeLog.Count);
            Assert.Equal(@"C:\new <br>", body.ChangeLog[0].Description);
            Assert.Equal(Description, body.ChangeLog[1].Description);
            source = MarkdownService.Compose(metadata, DocumentBodyToMarkdown.Convert(body));
            Assert.Contains(Row, source.Split('\n').Select(line => line.TrimEnd('\r')));
        }
    }

    [Theory]
    [InlineData("##")]
    [InlineData("###")]
    public void ReadBothHeadingFormatsAndResaveTwice(string prefix)
    {
        var input = $"""
            ## 4

            Текст родительского раздела

            {prefix} 4.1 Входной контроль

            Текст подраздела

            #### 4.1.1 Требования
            ##### 4.1.1.1 Условия
            ###### 4.1.1.1.1 Испытание

            Проверить

            ### 4.2 Проверка документов
            ## 5 Результаты
            """;
        for (int pass = 0; pass < 3; pass++)
        {
            var body = DocumentBodyParser.Parse(input);
            using var engine = new DocumentChangeEngine(body, new DocumentMetadata());
            Assert.Equal(2, body.Sections.Count);
            var first = body.Sections[0];
            Assert.Empty(first.Title);
            Assert.Equal("Текст родительского раздела", first.Body);
            Assert.Equal(2, first.Children.Count);
            Assert.Equal("4.1", first.Children[0].HierarchyPath);
            Assert.Equal("Текст подраздела", first.Children[0].Body);
            Assert.Equal("4.2", first.Children[1].HierarchyPath);
            var last = first.Children[0].Children.Single().Children.Single().Children.Single();
            Assert.Equal("4.1.1.1.1", last.HierarchyPath);
            Assert.Equal("Проверить", last.Body);
            input = DocumentBodyToMarkdown.Convert(body);
        }
    }

    [Fact]
    public void Section21IsNotTruncatedAndGapsDoNotAllocateEmptyNodes()
    {
        var input = string.Join("\n", Enumerable.Range(4, 18).Select(i => $"## {i} Раздел {i}"));
        var body = DocumentBodyParser.Parse(input + "\n### 21.1 Дочерний раздел");
        using var engine = new DocumentChangeEngine(body, new DocumentMetadata());
        Assert.Equal(18, body.Sections.Count);
        Assert.Equal("21.1", Assert.Single(body.Sections[^1].Children).HierarchyPath);
        var sparse = DocumentBodyParser.Parse("## 21 Контроль\n### 21.2147483647 Требование\n## 2147483647 Конец");
        Assert.Equal(2, sparse.Sections.Count);
        Assert.Equal("Требование", Assert.Single(sparse.Sections[0].Children).Title);
        Assert.Equal("Конец", sparse.Sections[1].Title);
    }

    [Fact]
    public void ExamplesInsideFencesAndUnnumberedSubheadingsStayInBody()
    {
        const string Input = """
            ## 4 Проверка
            ### Шаг 1

            ```markdown
            ## 5 Образец
            ### 4.1 Номер
            ```

            ### 2026 Год
            ### 4.1 Реальный подраздел
            """;
        var section = Assert.Single(DocumentBodyParser.Parse(Input).Sections);
        Assert.Contains("### Шаг 1", section.Body);
        Assert.Contains("## 5 Образец", section.Body);
        Assert.Contains("### 2026 Год", section.Body);
        Assert.Equal("Реальный подраздел", Assert.Single(section.Children).Title);
    }

    [Fact]
    public void KeepAuthorsAndAppendixContentAcrossRepeatedSaves()
    {
        var input = """
            ## Лист регистрации изменений

            | Дата ред. | Номер ред. | Разработал | Проверил | Краткое описание изменений |
            | :--- | :--- | :--- | :--- | :--- |
            | 11.12.2026 | 1 | Иванов | А | Узел\_1 \| Узел\_2 |
            | 27.12.2026 | 2 | Петров | Б | Дата ред. исправлена |

            ## Приложение 1
            Текстовое приложение

            Примечание

            ## Приложение 2
            Проверки

            Сводка

            ### Таблица № 1: Контроль\_1

            | 1 | 2 | 3 | 4 | 5 |

            ## Приложение 3
            Ведомость

            ### Таблица 2: Итоги
            Текст
            """;
        for (int pass = 0; pass < 3; pass++)
        {
            var body = DocumentBodyParser.Parse(input);
            var meta = new DocumentMetadata { Author = "Петров", Revision = "2" };
            using var engine = new DocumentChangeEngine(body, meta);
            Assert.Equal(["Иванов", "Петров"], body.ChangeLog.Select(row => row.Author).ToArray());
            Assert.Equal("Узел_1 | Узел_2", body.ChangeLog[0].Description);
            Assert.Equal("Дата ред. исправлена", body.ChangeLog[1].Description);
            Assert.Equal(3, body.Appendices.Count);
            Assert.Equal("Текстовое приложение", body.Appendices[0].Title);
            Assert.Equal("Примечание", body.Appendices[0].Body);
            Assert.Empty(body.Appendices[0].Sections);
            Assert.Equal("Сводка", body.Appendices[1].Body);
            var table = Assert.Single(body.Appendices[1].Sections);
            Assert.Equal("Контроль_1", table.Title);
            Assert.Equal(1, table.GlobalTableIndex);
            Assert.Equal("| 1 | 2 | 3 | 4 | 5 |", table.Body);
            Assert.Equal(2, Assert.Single(body.Appendices[2].Sections).GlobalTableIndex);
            input = DocumentBodyToMarkdown.Convert(meta, body, null);
        }
    }
}
