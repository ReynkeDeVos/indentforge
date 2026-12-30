using Microsoft.AspNetCore.Razor.Language;
using Microsoft.CodeAnalysis.CSharp;
using Microsoft.CodeAnalysis.CSharp.Syntax;
using Microsoft.CodeAnalysis;

var engine = RazorProjectEngine.Create(
    RazorConfiguration.Default,
    RazorProjectFileSystem.Create(Directory.GetCurrentDirectory())
);
var method = typeof(RazorCodeDocument).GetMethod(
    "GetCSharpDocument",
    System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance
)!;
string[] Errors(string path, string content)
{
    var kind = path.EndsWith(".razor") ? RazorFileKind.Component : RazorFileKind.Legacy;
    var doc = engine.Process(
        RazorSourceDocument.Create(content, path),
        kind,
        [],
        TagHelperCollection.Empty
    );
    var result = (RazorCSharpDocument)method.Invoke(doc, null)!;
    return result
        .Diagnostics
        .Where(x => x.Severity == RazorDiagnosticSeverity.Error)
        .Select(x => x.Id)
        .Order()
        .ToArray();
}
// Everything that has to stay the same. The order of modifiers and of the using lines in a file or
// namespace may change, and a comma after the last item of a list may come or go.
static IEnumerable<string> Shape(SyntaxTree tree)
{
    var root = tree.GetRoot();
    foreach (var item in root.DescendantNodesAndTokens(n => n is not UsingDirectiveSyntax))
    {
        if (item.AsNode() is UsingDirectiveSyntax line)
        {
            var lines = line.Parent!.ChildNodes().OfType<UsingDirectiveSyntax>();
            if (line == lines.First())
                foreach (var text in lines.Select(Text).Order())
                    yield return text;
            continue;
        }
        if (item.IsNode)
        {
            yield return $"{item.RawKind}";
            continue;
        }
        var token = item.AsToken();
        var modifiers = token.Parent switch
        {
            MemberDeclarationSyntax n => n.Modifiers,
            AccessorDeclarationSyntax n => n.Modifiers,
            LocalFunctionStatementSyntax n => n.Modifiers,
            AnonymousFunctionExpressionSyntax n => n.Modifiers,
            _ => default,
        };
        if (modifiers.Contains(token))
        {
            if (token == modifiers[0])
                foreach (var text in modifiers.Select(m => m.Text).Order())
                    yield return text;
            continue;
        }
        var last = token.IsKind(SyntaxKind.CommaToken)
            && token.GetNextToken().Kind() is SyntaxKind.CloseBraceToken or SyntaxKind.CloseBracketToken
            && token.GetNextToken().Parent == token.Parent
            && !token.GetPreviousToken().IsKind(SyntaxKind.OpenBraceToken);
        if (last && token.Parent is InitializerExpressionSyntax
                or AnonymousObjectCreationExpressionSyntax
                or CollectionExpressionSyntax
                or SwitchExpressionSyntax
                or EnumDeclarationSyntax)
            continue;
        yield return $"{token.RawKind} {token.Text} {token.IsMissing}";
    }
    static string Text(SyntaxNode n) => string.Join(' ', n.DescendantTokens().Select(t => t.Text));
}
static IEnumerable<string> Comments(SyntaxTree tree) => tree
    .GetRoot()
    .DescendantTrivia()
    .Where(t => t.Kind() is SyntaxKind.SingleLineCommentTrivia or SyntaxKind.MultiLineCommentTrivia)
    .Select(t => t.ToString().Trim().ReplaceLineEndings("\n"))
    .Order();
var options = CSharpParseOptions.Default.WithLanguageVersion(LanguageVersion.Preview);
foreach (var repo in args)
{
    int cs = 0, razor = 0, different = 0, errors = 0;
    foreach (var src in File.ReadLines(repo + ".files"))
    {
        var ext = Path.GetExtension(src);
        if (ext is not (".cs" or ".razor" or ".cshtml"))
            continue;
        var a = File.ReadAllText(src);
        var b = File.ReadAllText(repo + ".out" + src[repo.Length..]);
        if (a == b)
            continue;
        if (ext == ".cs")
        {
            cs++;
            var x = CSharpSyntaxTree.ParseText(a, options);
            var y = CSharpSyntaxTree.ParseText(b, options);
            if (!Shape(x).SequenceEqual(Shape(y)) || !Comments(x).SequenceEqual(Comments(y)))
            {
                different++;
                Console.WriteLine("C# " + src);
            }
        }
        else
        {
            razor++;
            var x = Errors(src, a);
            var y = Errors(src, b);
            if (!x.SequenceEqual(y))
            {
                errors++;
                Console.WriteLine($"Razor {src}: {string.Join(',',x)} => {string.Join(',',y)}");
            }
        }
    }
    Console.WriteLine(
        $"{repo} {cs} C# changed, {different} different token or node sequences, {razor} Razor changed, {errors} different diagnostics"
    );
}
