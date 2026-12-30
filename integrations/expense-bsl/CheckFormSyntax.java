import com.github._1c_syntax.bsl.parser.BSLLexer;
import com.github._1c_syntax.bsl.parser.BSLParser;
import com.github._1c_syntax.bsl.parser.BSLTokenizer;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.security.MessageDigest;
import java.util.ArrayDeque;
import java.util.HexFormat;
import java.util.Locale;
import org.antlr.v4.runtime.ParserRuleContext;
import org.antlr.v4.runtime.Token;
import org.antlr.v4.runtime.atn.ATNDeserializer;
import org.antlr.v4.runtime.tree.ErrorNode;
import org.antlr.v4.runtime.tree.ParseTree;

/** CI only. Read the two modules as data and never execute them. */
public final class CheckFormSyntax {
    private record Source(String name, String text, String sha256) {
        static Source read(String name, String file) throws Exception {
            byte[] bytes = Files.readAllBytes(Path.of(file));
            String hash = HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(bytes));
            String body = StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes)).toString();
            return new Source(name, body.startsWith("\uFEFF") ? body.substring(1) : body, hash);
        }
    }

    private enum Problem { SYNTAX, UNKNOWN_TOKEN, INCOMPLETE_ACCESS }

    private static final class Rejected extends RuntimeException {
        final Problem problem;

        Rejected(Problem problem, int line) {
            super(problem + " at line " + line);
            this.problem = problem;
        }
    }

    private record Counts(int tokens, int procedures, int functions) {}

    private static Counts parse(String text) {
        var tokenizer = new BSLTokenizer(text);
        var tokens = tokenizer.getTokens();
        int offset = 0;
        for (Token token : tokens) {
            if (token.getType() == Token.EOF) {
                continue;
            }
            // The lexer hides unknown characters. Comments and whitespace are expected.
            if (token.getType() == BSLLexer.UNKNOWN || token.getType() == BSLLexer.ANNOTATION_UNKNOWN) {
                throw new Rejected(Problem.UNKNOWN_TOKEN, token.getLine());
            }
            if (!text.startsWith(token.getText(), offset)) {
                throw new IllegalStateException("Token coverage mismatch");
            }
            offset += token.getText().length();
        }
        if (offset != text.length() || tokens.isEmpty() || tokens.getLast().getType() != Token.EOF) {
            throw new IllegalStateException("Incomplete token stream");
        }

        int procedures = 0;
        int functions = 0;
        var nodes = new ArrayDeque<ParseTree>();
        nodes.push(tokenizer.getAst());
        while (!nodes.isEmpty()) {
            ParseTree node = nodes.pop();
            // Recovery may insert a missing token or retain an exception on a rule.
            if (node instanceof ErrorNode error) {
                throw new Rejected(Problem.SYNTAX, error.getSymbol().getLine());
            }
            if (node instanceof ParserRuleContext rule && rule.exception != null) {
                throw new Rejected(Problem.SYNTAX, rule.getStart().getLine());
            }
            if (node instanceof BSLParser.IncompleteAccessContext access) {
                throw new Rejected(Problem.INCOMPLETE_ACCESS, access.getStart().getLine());
            }
            if (node instanceof BSLParser.ProcedureContext) procedures++;
            if (node instanceof BSLParser.FunctionContext) functions++;
            for (int i = node.getChildCount() - 1; i >= 0; i--) {
                nodes.push(node.getChild(i));
            }
        }
        return new Counts(tokens.size() - 1, procedures, functions);
    }

    private static String report(Source source) {
        Counts counts;
        try {
            counts = parse(source.text());
        } catch (Rejected ex) {
            throw new IllegalStateException(source.name() + " " + ex.getMessage());
        }
        if (counts.procedures() < 2) {
            throw new IllegalStateException(source.name() + " missing form procedures");
        }
        return String.format(Locale.ROOT,
            "{\"name\":\"%s\",\"sha256\":\"%s\",\"tokens\":%d,\"procedures\":%d,\"functions\":%d,\"errors\":0}",
            source.name(), source.sha256(), counts.tokens(), counts.procedures(), counts.functions());
    }

    private static void requireRejection(String changed, Problem expected) {
        try {
            parse(changed);
        } catch (Rejected ex) {
            if (ex.problem != expected) throw ex;
            return;
        }
        throw new IllegalStateException("Negative control accepted: " + expected);
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 4 || !args[2].matches("[a-f0-9]{64}")) {
            throw new IllegalArgumentException("Expected Check, Workbook, jar SHA-256 and report");
        }
        Source check = Source.read("Check", args[0]);
        Source workbook = Source.read("Workbook", args[1]);
        if (ATNDeserializer.SERIALIZED_VERSION != 3) {
            throw new IllegalStateException("Wrong grammar runtime for this BSL parser");
        }
        String modules = report(check) + "," + report(workbook);

        // Only a specific syntax finding counts as rejection. A parser crash fails CI.
        requireRejection(check.text().replace("Рассчитать(Команда)", "Рассчитать(Команда"), Problem.SYNTAX);
        requireRejection("$" + check.text(), Problem.UNKNOWN_TOKEN);
        requireRejection(workbook.text().replace("Части = Новый Массив;", "Части.;"), Problem.INCOMPLETE_ACCESS);

        String json = """
            {"schema":"rentgen.expense.syntax/1","server":"bsl-language-server-1.0.5",
            "jar_sha256":"%s","parser":"bsl-parser-0.37.2","atn_version":3,"modules":[%s],
            "rejected":["missing_paren","unknown_token","incomplete_access"],"native_session":false}
            """.formatted(args[2], modules);
        Files.writeString(Path.of(args[3]), json, StandardOpenOption.CREATE_NEW);
    }
}
