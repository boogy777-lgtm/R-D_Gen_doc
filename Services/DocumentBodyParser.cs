using System;
using System.Collections.Generic;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using AvaloniaApp.Models;
using AvaloniaApp.Services.Markdown;
using Markdig.Syntax;

namespace AvaloniaApp.Services;

/// <summary>
/// Читает структуру документа по заголовкам Markdown и правилам
/// <see cref="MarkdownSyntaxDictionary"/>.
/// </summary>
public static class DocumentBodyParser
{
    /// <summary>
    /// Извлекает DocumentBody из markdown. Не идеален — работает только с выводом DocumentBodyToMarkdown.
    /// </summary>
    public static DocumentBody Parse(string markdownBody)
    {
        var body = new DocumentBody();

        if (string.IsNullOrWhiteSpace(markdownBody))
        {
            return body;
        }

        var lines = markdownBody.Split('\n').Select(l => l.TrimEnd('\r')).ToList();
        // Только заголовки корневых блоков. В примерах кода могут быть те же строки.
        var headings = Markdig.Markdown.Parse(markdownBody).OfType<HeadingBlock>().Select(h => h.Line).ToHashSet();
        var sections = new Dictionary<string, BodySection>(StringComparer.Ordinal);
        bool Boundary(int index) => headings.Contains(index) &&
            (IsTopLevelHeader(lines[index]) || MarkdownSyntaxDictionary.MatchSection(lines[index]).Success);
        int i = 0;

        while (i < lines.Count)
        {
            if (!headings.Contains(i))
            {
                i++;
                continue;
            }

            var line = lines[i];

            // Section header (supports hierarchy: «4», «4.1», «4.1.1»)
            var sectionMatch = MarkdownSyntaxDictionary.MatchSection(line);
            if (sectionMatch.Success)
            {
                string numberPath = sectionMatch.Groups[1].Value;
                string title = MdFormatHelper.DecodePlain(sectionMatch.Groups[2].Value);

                // Collect content until next header
                var content = new StringBuilder();
                i++;
                while (i < lines.Count && !Boundary(i))
                {
                    content.AppendLine(lines[i]);
                    i++;
                }

                var contentText = content.ToString().Trim();

                // Top-level section numbers: 1, 2, 3 — фиксированные секции.
                // 4+ — пользовательские секции центральной части.
                int topLevelNumber = ParseTopLevelNumber(numberPath);

                if (topLevelNumber == 1 && title.Contains(MarkdownSyntaxDictionary.PurposeTitleMarker))
                {
                    body.Purpose = contentText;
                }
                else if (topLevelNumber == 2 && title.Contains(MarkdownSyntaxDictionary.ScopeTitleMarker))
                {
                    body.Scope = contentText;
                }
                else if (topLevelNumber == 3 && title.Contains(MarkdownSyntaxDictionary.TermsTitleMarker))
                {
                    int pos = 0;
                    foreach (Match m in MarkdownSyntaxDictionary.BulletTerm.Matches(contentText))
                    {
                        body.Terms.Add(new TermPair
                        {
                            Position = pos++,
                            Term = MdFormatHelper.DecodePlain(m.Groups[1].Value),
                            Definition = MdFormatHelper.DecodePlain(m.Groups[2].Value),
                        });
                    }
                }
                else if (topLevelNumber >= MarkdownSyntaxDictionary.FirstUserSectionNumber)
                {
                    // Иерархия: «4» — верхний, «4.1» — подраздел верхнего, и т.д.
                    AddSectionHierarchical(body, sections, numberPath, title, contentText);
                }

                continue;
            }

            // Appendix header: «## Приложение N»
            var appendixMatch = MarkdownSyntaxDictionary.AppendixHeader.Match(line);
            if (appendixMatch.Success && int.TryParse(appendixMatch.Groups[1].Value, out var appendixNumber))
            {
                var appendix = new BodyAppendix { Position = appendixNumber };
                int start = ++i;
                BodySection? table = null;
                while (i < lines.Count && !Boundary(i))
                {
                    var header = headings.Contains(i) ? MarkdownSyntaxDictionary.AppendixTable.Match(lines[i]) : Match.Empty;
                    if (header.Success)
                    {
                        ReadAppendixText(appendix, table, lines, start, i);
                        table = new BodySection
                        {
                            Position = appendix.Sections.Count,
                            Title = MdFormatHelper.DecodePlain(header.Groups[2].Value.Trim()),
                        };
                        appendix.Sections.Add(table);
                        start = i + 1;
                    }

                    i++;
                }

                ReadAppendixText(appendix, table, lines, start, i);
                body.Appendices.Add(appendix);
                continue;
            }

            // ## Обучение
            if (line.StartsWith(MarkdownSyntaxDictionary.Level2Prefix)
                && line.Contains(MarkdownSyntaxDictionary.TrainingHeader.Substring(MarkdownSyntaxDictionary.Level2PrefixLength)))
            {
                i++;
                string? currentSub = null;
                var subContent = new StringBuilder();
                while (i < lines.Count && !Boundary(i))
                {
                    if (headings.Contains(i) && lines[i].StartsWith(MarkdownSyntaxDictionary.PrimaryTrainingSubHeader))
                    {
                        if (currentSub != null && subContent.Length > 0)
                        {
                            ApplyTrainingSubBody(body, currentSub, subContent);
                        }

                        currentSub = MarkdownSyntaxDictionary.PrimaryTrainingMarker;
                        subContent.Clear();
                        i++;
                        continue;
                    }

                    if (headings.Contains(i) && lines[i].StartsWith(MarkdownSyntaxDictionary.RecurrentTrainingSubHeader))
                    {
                        if (currentSub != null && subContent.Length > 0)
                        {
                            ApplyTrainingSubBody(body, currentSub, subContent);
                        }

                        currentSub = MarkdownSyntaxDictionary.RecurrentTrainingMarker;
                        subContent.Clear();
                        i++;
                        continue;
                    }

                    subContent.AppendLine(lines[i]);
                    i++;
                }

                if (currentSub != null && subContent.Length > 0)
                {
                    ApplyTrainingSubBody(body, currentSub, subContent);
                }

                continue;
            }

            // ## Ссылки
            if (line.StartsWith(MarkdownSyntaxDictionary.Level2Prefix)
                && line.Contains(MarkdownSyntaxDictionary.ReferencesHeader.Substring(MarkdownSyntaxDictionary.Level2PrefixLength)))
            {
                i++;
                var content = new StringBuilder();
                while (i < lines.Count && !Boundary(i))
                {
                    content.AppendLine(lines[i]);
                    i++;
                }

                var text = content.ToString();
                var subMatches = MarkdownSyntaxDictionary.SubHeader.Matches(text);
                foreach (Match sub in subMatches)
                {
                    if (sub.Groups[1].Value.Contains(MarkdownSyntaxDictionary.ParentDocumentTitleMarker))
                    {
                        var start = sub.Index + sub.Length;
                        var end = subMatches.Cast<Match>().Where(m => m.Index > sub.Index).Select(m => m.Index).DefaultIfEmpty(text.Length).Min();
                        body.ParentDocument = MdFormatHelper.DecodePlain(MdFormatHelper.Unformat(text.Substring(start, end - start).Trim(), MdSyntax.Wikilink));
                    }
                    else if (sub.Groups[1].Value.Contains(MarkdownSyntaxDictionary.RelatedDocumentsTitleMarker))
                    {
                        var start = sub.Index + sub.Length;
                        var end = subMatches.Cast<Match>().Where(m => m.Index > sub.Index).Select(m => m.Index).DefaultIfEmpty(text.Length).Min();
                        var subText = text.Substring(start, end - start);
                        foreach (Match b in MarkdownSyntaxDictionary.BulletPlain.Matches(subText))
                        {
                            if (!string.IsNullOrWhiteSpace(b.Groups[1].Value))
                            {
                                body.RelatedDocuments.Add(new StringItem
                                {
                                    Value = MdFormatHelper.DecodePlain(MdFormatHelper.Unformat(b.Groups[1].Value.Trim(), MdSyntax.Wikilink)),
                                });
                            }
                        }
                    }
                }

                continue;
            }

            // ## Лист регистрации изменений
            if (line.StartsWith(MarkdownSyntaxDictionary.Level2Prefix)
                && line.Contains(MarkdownSyntaxDictionary.ChangeLogHeader.Substring(MarkdownSyntaxDictionary.Level2PrefixLength)))
            {
                i++;
                int pos = 0;
                while (i < lines.Count && !Boundary(i))
                {
                    var rowLine = lines[i];
                    if (rowLine.StartsWith(MarkdownSyntaxDictionary.TableSeparator))
                    {
                        var cells = ChangeLogCells(rowLine);
                        if (cells.Count >= 5 && cells[0] != MarkdownSyntaxDictionary.LegacyChangeLogDateHeader
                            && cells[0] != MarkdownSyntaxDictionary.ChangeLogDateHeaderToken
                            && !cells[0].StartsWith(MarkdownSyntaxDictionary.MarkdownTableSeparatorMarker))
                        {
                            body.ChangeLog.Add(new ChangeLogRow
                            {
                                Position = pos++,
                                Date = cells[0],
                                Revision = cells[1],
                                Author = cells[2],
                                Reviewer = cells[3],
                                Description = string.Join(MarkdownSyntaxDictionary.TableSeparator, cells.Skip(4)),
                            });
                        }
                    }

                    i++;
                }

                continue;
            }

            i++;
        }

        return body;
    }

    private static List<string> ChangeLogCells(string line)
    {
        List<string> cells = [];
        int start = 1;
        for (int i = start; i < line.Length; i++)
        {
            if (line[i] == MarkdownSyntaxDictionary.EscapeCharacter)
            {
                i++;
            }
            else if (line[i] == MarkdownSyntaxDictionary.TableSeparator)
            {
                cells.Add(MdFormatHelper.DecodePlain(line[start..i].Trim(), changeLogDescription: cells.Count == 4));
                start = i + 1;
            }
        }

        if (start < line.Length && !string.IsNullOrWhiteSpace(line[start..]))
        {
            cells.Add(MdFormatHelper.DecodePlain(line[start..].Trim(), changeLogDescription: cells.Count == 4));
        }

        return cells;
    }

    /// <summary>
    /// Определяет границу для секций Обучение/Ссылки: следующий «## » или «# ».
    /// </summary>
    private static bool IsTopLevelHeader(string line) =>
        line.StartsWith(MarkdownSyntaxDictionary.Level2Prefix)
        || line.StartsWith(MarkdownSyntaxDictionary.Level1Prefix);

    /// <summary>
    /// Применяет накопленное содержимое подсекции обучения к <paramref name="body"/>.
    /// </summary>
    private static void ApplyTrainingSubBody(DocumentBody body, string subKind, StringBuilder subContent)
    {
        var value = subContent.ToString().Trim();
        if (subKind == MarkdownSyntaxDictionary.PrimaryTrainingMarker)
        {
            body.PrimaryTraining = value;
        }
        else
        {
            body.RecurrentTraining = value;
        }
    }

    /// <summary>
    /// Извлекает верхний уровень номера из «4.1.2» → 4.
    /// </summary>
    private static int ParseTopLevelNumber(string numberPath)
    {
        var dotIndex = numberPath.IndexOf('.');
        var head = dotIndex >= 0 ? numberPath[..dotIndex] : numberPath;
        return int.TryParse(head, out var n) ? n : -1;
    }

    // Числа задают связь с родителем. Память выделяется только под реально встреченные разделы.
    private static void AddSectionHierarchical(
        DocumentBody body, Dictionary<string, BodySection> sections, string path, string title, string text)
    {
        int dot = path.LastIndexOf('.');
        var siblings = dot >= 0 && sections.TryGetValue(path[..dot], out var parent)
            ? parent.Children
            : body.Sections;
        var section = new BodySection { Position = siblings.Count, Title = title, Body = text };
        siblings.Add(section);
        sections[path] = section;
    }

    private static void ReadAppendixText(
        BodyAppendix appendix, BodySection? table, List<string> lines, int start, int end)
    {
        var text = string.Join(Environment.NewLine, lines.GetRange(start, end - start)).Trim();
        if (table != null)
        {
            table.Body = text;
            return;
        }

        int newline = text.IndexOf('\n');
        appendix.Title = MdFormatHelper.DecodePlain(newline < 0 ? text : text[..newline].TrimEnd());
        appendix.Body = newline < 0 ? string.Empty : text[(newline + 1)..].Trim();
    }
}
