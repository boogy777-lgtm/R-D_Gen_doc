namespace AvaloniaApp.Services.DocxConverters;

/// <summary>
/// Исходный Markdown нужен для чтения экранированных ячеек ЛРИ по координатам Markdig.
/// </summary>
internal sealed record DocxContext(DocxProfile Profile, string? Markdown = null);
