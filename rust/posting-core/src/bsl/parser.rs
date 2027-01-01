//! Bounded reader for the expression and statement forms used by the client functions.
use super::syntax::*;

#[cfg(test)]
mod tests;

const MAX_BYTES: usize = 32 * 1024;
const MAX_TOKENS: usize = 4096;
const MAX_BLOCKS: usize = 12;
const MAX_EXPR: usize = 32;

fn syntax(line: usize) -> Fault {
    Fault {
        code: "BSL_SYNTAX",
        line,
    }
}

fn limit(line: usize) -> Fault {
    Fault {
        code: "BSL_LIMIT",
        line,
    }
}

fn initial(c: char) -> bool {
    matches!(c, 'a'..='z' | 'A'..='Z' | 'А'..='я' | 'Ё' | 'ё' | '_')
}

struct Token {
    text: String,
    line: usize,
}

fn lex(source: &str, mut line: usize) -> Outcome<Vec<Token>> {
    if line == 0 {
        return Err(syntax(1));
    }
    if source.len() > MAX_BYTES {
        return Err(limit(line));
    }
    let mut input = source.chars().peekable();
    let mut tokens = Vec::new();
    while let Some(c) = input.next() {
        match c {
            ' ' | '\t' => continue,
            '\r' | '\n' => {
                if c == '\r' {
                    let _ = input.next_if_eq(&'\n');
                }
                line = line.checked_add(1).ok_or_else(|| limit(line))?;
                continue;
            }
            '/' if input.next_if_eq(&'/').is_some() => {
                while input.next_if(|&c| c != '\n' && c != '\r').is_some() {}
                continue;
            }
            _ => {}
        }
        if tokens.len() == MAX_TOKENS {
            return Err(limit(line));
        }
        let mut text = String::from(c);
        match c {
            '"' => loop {
                // Keep the leading quote as the token tag. BSL doubles embedded quotes.
                match input.next() {
                    None | Some('\r' | '\n' | '\0') => return Err(syntax(line)),
                    Some('"') if input.next_if_eq(&'"').is_none() => break,
                    Some(c) => text.push(c),
                }
            },
            c if initial(c) || c == '&' => {
                while let Some(c) = input.next_if(|&c| initial(c) || c.is_ascii_digit()) {
                    text.push(c);
                }
                text = text.to_lowercase();
            }
            '0'..='9' => {
                while let Some(c) = input.next_if(char::is_ascii_digit) {
                    text.push(c);
                }
                if input.peek().is_some_and(|&c| initial(c)) {
                    return Err(syntax(line));
                }
            }
            '<' if input.next_if_eq(&'>').is_some() => text.push('>'),
            '>' if input.next_if_eq(&'=').is_some() => text.push('='),
            '(' | ')' | ',' | ';' | '.' | '[' | ']' | '=' | '>' | '+' | '-' | '?' => {}
            _ => return Err(syntax(line)),
        }
        tokens.push(Token { text, line });
    }
    // Empty text is reserved for EOF and can never be consumed as an identifier.
    tokens.push(Token {
        text: String::new(),
        line,
    });
    Ok(tokens)
}

pub(super) fn parse(source: &str, first_line: usize) -> Outcome<Vec<Function>> {
    let mut p = Parser {
        tokens: lex(source, first_line)?,
        pos: 0,
    };
    let mut functions = Vec::<Function>::new();
    loop {
        if functions.len() == 16 {
            return Err(limit(p.line()));
        }
        p.expect("&наклиенте")?;
        let line = p.line();
        p.expect("функция")?;
        let name = p.name()?;
        if functions.iter().any(|f| f.name == name) {
            return Err(syntax(line));
        }
        let mut params = Vec::new();
        p.expect("(")?;
        if !p.eat(")") {
            loop {
                let line = p.line();
                let param = p.name()?;
                if params.contains(&param) {
                    return Err(syntax(line));
                }
                params.push(param);
                if p.eat(")") {
                    break;
                }
                p.expect(",")?;
            }
        }
        let body = p.block(0)?;
        p.expect("конецфункции")?;
        functions.push(Function {
            line,
            name,
            params,
            body,
        });
        if p.peek().is_empty() {
            return Ok(functions);
        }
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &str {
        &self.tokens[self.pos].text
    }

    fn line(&self) -> usize {
        self.tokens[self.pos].line
    }

    fn eat(&mut self, word: &str) -> bool {
        if self.peek() != word {
            return false;
        }
        self.pos += 1;
        true
    }

    fn expect(&mut self, word: &str) -> Outcome<()> {
        if !self.eat(word) {
            return Err(syntax(self.line()));
        }
        Ok(())
    }

    fn name(&mut self) -> Outcome<String> {
        const RESERVED: &str = "если тогда иначеесли иначе конецесли для каждого из по пока цикл \
            конеццикла возврат функция конецфункции процедура конецпроцедуры перем знач экспорт \
            попытка исключение конецпопытки вызватьисключение прервать продолжить перейти выполнить \
            добавитьобработчик удалитьобработчик асинх ждать новый не и или истина ложь неопределено \
            if then elsif else endif for each in to while do enddo return function endfunction \
            procedure endprocedure var val export try except endtry raise break continue goto execute \
            addhandler removehandler async await new not and or true false undefined null";
        let name = self.peek();
        if !name.starts_with(initial) || RESERVED.split_ascii_whitespace().any(|word| word == name)
        {
            return Err(syntax(self.line()));
        }
        let name = name.to_owned();
        self.pos += 1;
        Ok(name)
    }

    fn block(&mut self, depth: usize) -> Outcome<Vec<Statement>> {
        if depth > MAX_BLOCKS {
            return Err(limit(self.line()));
        }
        let mut body = Vec::new();
        loop {
            let line = self.line();
            let kind = match self.peek() {
                "" | "конецфункции" | "конеццикла" | "иначеесли" | "иначе" | "конецесли" => {
                    break
                }
                "если" => {
                    self.pos += 1;
                    let mut branches = Vec::new();
                    let mut branch_line = line;
                    loop {
                        let condition = self.expression()?;
                        self.expect("тогда")?;
                        branches.push(Branch {
                            line: branch_line,
                            condition,
                            body: self.block(depth + 1)?,
                        });
                        branch_line = self.line();
                        if !self.eat("иначеесли") {
                            break;
                        }
                    }
                    let other = if self.eat("иначе") {
                        self.block(depth + 1)?
                    } else {
                        Vec::new()
                    };
                    self.expect("конецесли")?;
                    Kind::If(branches, other)
                }
                "для" => {
                    self.pos += 1;
                    self.expect("каждого")?;
                    let item = self.name()?;
                    self.expect("из")?;
                    let source = self.expression()?;
                    self.expect("цикл")?;
                    let items = self.block(depth + 1)?;
                    self.expect("конеццикла")?;
                    Kind::Each(item, source, items)
                }
                "возврат" => {
                    self.pos += 1;
                    Kind::Return(self.expression()?)
                }
                word if word.starts_with(initial) => {
                    // Stop before the first '='. Subsequent '=' tokens are comparisons.
                    let mut budget = MAX_EXPR;
                    let lhs = self.expr(5, &mut budget)?;
                    match lhs {
                        Expr::Var(name) if self.eat("=") => Kind::Assign(name, self.expression()?),
                        Expr::Field(base, field) if self.eat("=") => {
                            let Expr::Var(name) = *base else {
                                return Err(syntax(line));
                            };
                            Kind::SetField(name, field, self.expression()?)
                        }
                        call @ (Expr::Method(..) | Expr::Call(..)) => Kind::Invoke(call),
                        _ => return Err(syntax(line)),
                    }
                }
                _ => return Err(syntax(line)),
            };
            self.expect(";")?;
            body.push(Statement { line, kind });
        }
        Ok(body)
    }

    fn expression(&mut self) -> Outcome<Expr> {
        let mut budget = MAX_EXPR;
        self.expr(0, &mut budget)
    }

    // Grouping, argument subtrees and postfix chains share one bound. This also
    // limits the depth of left-associated trees when later evaluated or dropped.
    fn spend(&self, budget: &mut usize) -> Outcome<()> {
        *budget = budget.checked_sub(1).ok_or_else(|| limit(self.line()))?;
        Ok(())
    }

    fn args(&mut self, budget: &mut usize) -> Outcome<Vec<Expr>> {
        let mut args = Vec::new();
        if !self.eat(")") {
            loop {
                args.push(self.expr(0, budget)?);
                if self.eat(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        Ok(args)
    }

    fn expr(&mut self, min: u8, budget: &mut usize) -> Outcome<Expr> {
        self.spend(budget)?;
        let mut left = match self.peek() {
            "истина" | "ложь" => {
                let value = self.peek() == "истина";
                self.pos += 1;
                Expr::Bool(value)
            }
            "неопределено" => {
                self.pos += 1;
                Expr::Undefined
            }
            "новый" => {
                self.pos += 1;
                let ty = self.name()?;
                let args = if self.eat("(") {
                    self.args(budget)?
                } else {
                    Vec::new()
                };
                Expr::New(ty, args)
            }
            "?" => {
                self.pos += 1;
                self.expect("(")?;
                let choice = self.expr(0, budget)?;
                self.expect(",")?;
                let yes = self.expr(0, budget)?;
                self.expect(",")?;
                let no = self.expr(0, budget)?;
                self.expect(")")?;
                Expr::Choose(Box::new(choice), Box::new(yes), Box::new(no))
            }
            "(" => {
                self.pos += 1;
                let value = self.expr(0, budget)?;
                self.expect(")")?;
                value
            }
            "не" | "-" => {
                // Comparisons bind more tightly than 'Не', addition less tightly than negation.
                let (op, prec) = if self.eat("не") {
                    (Unary::Not, 3)
                } else {
                    self.pos += 1;
                    (Unary::Neg, 5)
                };
                Expr::Unary(op, Box::new(self.expr(prec, budget)?))
            }
            text if text.starts_with('"') => {
                let value = text[1..].to_owned();
                self.pos += 1;
                Expr::Text(value)
            }
            text if text.starts_with(|c: char| c.is_ascii_digit()) => {
                let value = text.parse().map_err(|_| limit(self.line()))?;
                self.pos += 1;
                Expr::Number(value)
            }
            _ => {
                let name = self.name()?;
                if self.eat("(") {
                    Expr::Call(name, self.args(budget)?)
                } else {
                    Expr::Var(name)
                }
            }
        };
        loop {
            if self.eat(".") {
                self.spend(budget)?;
                let name = self.name()?;
                left = if self.eat("(") {
                    Expr::Method(Box::new(left), name, self.args(budget)?)
                } else {
                    Expr::Field(Box::new(left), name)
                };
                continue;
            }
            if self.eat("[") {
                self.spend(budget)?;
                let index = self.expr(0, budget)?;
                self.expect("]")?;
                left = Expr::Index(Box::new(left), Box::new(index));
                continue;
            }
            let (prec, op) = match self.peek() {
                "и" => (1, Binary::And),
                "=" => (3, Binary::Equal),
                "<>" => (3, Binary::NotEqual),
                ">" => (3, Binary::Greater),
                ">=" => (3, Binary::GreaterEqual),
                "+" => (4, Binary::Add),
                _ => break,
            };
            if prec < min {
                break;
            }
            self.pos += 1;
            let right = self.expr(prec + 1, budget)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }
}
