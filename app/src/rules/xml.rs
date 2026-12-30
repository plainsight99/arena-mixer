//! A small XML reader (elements and attributes only), enough for Resolume's composition (.avc) and Advanced
//! Output preset (.xml) files.
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub tag: String,
    pub attrs: HashMap<String, String>,
    pub children: Vec<Node>,
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = rest.find(';').and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let n = name.strip_prefix('#')?;
                    char::from_u32(n.strip_prefix('x').map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?)?
                }
            };
            Some((c, end + 1))
        });
        let (c, len) = found.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[len..];
    }
    out + rest
}

fn name_end(s: &str) -> usize {
    s.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))).unwrap_or(s.len())
}

/// The inside of a tag after its name: (attributes, closes itself, bytes up to and including '>').
fn attributes(s: &str) -> Option<(HashMap<String, String>, bool, usize)> {
    let mut attrs = HashMap::new();
    let mut rest = s;
    loop {
        rest = rest.trim_start();
        if let Some(end) = rest.strip_prefix("/>").or_else(|| rest.strip_prefix('>')) {
            return Some((attrs, rest.starts_with('/'), s.len() - end.len()));
        }
        let n = name_end(rest);
        if n == 0 {
            return None;
        }
        let value = rest[n..].trim_start().strip_prefix('=')?.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (text, after) = value[1..].split_once(quote)?;
        attrs.insert(rest[..n].to_string(), unescape(text));
        rest = after;
    }
}

/// The first element of an XML text. Text content, comments and declarations are ignored.
pub fn parse(text: &str) -> Option<Node> {
    let mut stack = vec![Node::default()];
    let mut rest = text;
    fn close(stack: &mut Vec<Node>) {
        if stack.len() > 1 {
            let done = stack.pop().unwrap_or_default();
            stack.last_mut().unwrap().children.push(done);
        }
    }
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let skip = [("<!--", "-->"), ("<?", "?>"), ("<!", ">")].into_iter().find(|(start, _)| rest.starts_with(start));
        if let Some((_, end)) = skip {
            rest = rest.split_once(end).map_or("", |x| x.1);
            continue;
        }
        let ending = rest.starts_with("</");
        let body = &rest[1 + usize::from(ending)..];
        let n = name_end(body);
        match attributes(&body[n..]).filter(|_| n > 0) {
            Some((attrs, closed, len)) => {
                if ending {
                    close(&mut stack);
                } else {
                    stack.push(Node { tag: body[..n].into(), attrs, children: vec![] });
                    if closed {
                        close(&mut stack);
                    }
                }
                rest = &body[n + len..];
            }
            None => rest = &rest[1..],
        }
    }
    while stack.len() > 1 {
        close(&mut stack);
    }
    stack.pop()?.children.into_iter().next()
}

/// The number at the start of a text ("12.5 px" -> 12.5).
pub fn number(s: &str) -> Option<f64> {
    let s = s.trim_start();
    let mut end = 0;
    let mut seen_exponent = false;
    for (i, c) in s.char_indices() {
        let before = s[..i].chars().last();
        let fits = match c {
            '0'..='9' => true,
            '+' | '-' => matches!(before, None | Some('e' | 'E')),
            '.' => !s[..i].contains('.') && !seen_exponent,
            'e' | 'E' => before.is_some_and(|b| b.is_ascii_digit() || b == '.') && !std::mem::replace(&mut seen_exponent, true),
            _ => false,
        };
        if !fits {
            break;
        }
        end = i + 1;
    }
    // drop an exponent or a sign without digits after it
    (1..=end).rev().find_map(|n| s[..n].parse().ok())
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.get(name).map(String::as_str)
    }
    pub fn attr_num(&self, name: &str) -> Option<f64> {
        self.attr(name).and_then(number)
    }
    /// Direct children with a tag.
    pub fn kids<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |c| c.tag == tag)
    }
    pub fn kid(&self, tag: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.tag == tag)
    }
    pub fn kid_named(&self, tag: &str, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.tag == tag && c.attr("name") == Some(name))
    }
    /// Follow a path of tags.
    pub fn at(&self, tags: &[&str]) -> Option<&Node> {
        tags.iter().try_fold(self, |n, t| n.kid(t))
    }
    /// The first descendant with a tag.
    pub fn find(&self, tag: &str) -> Option<&Node> {
        self.children.iter().find_map(|c| if c.tag == tag { Some(c) } else { c.find(tag) })
    }
    /// A parameter (Param, ParamRange, ParamChoice, ...) by name, directly inside a Params block of this node.
    pub fn param(&self, name: &str) -> Option<&Node> {
        self.kids("Params").find_map(|ps| ps.children.iter().find(|c| c.attr("name") == Some(name)))
    }
    /// The same, only in the Params block with this name.
    pub fn param_in(&self, block: &str, name: &str) -> Option<&Node> {
        self.kids("Params").filter(|ps| ps.attr("name") == Some(block)).find_map(|ps| ps.children.iter().find(|c| c.attr("name") == Some(name)))
    }
    /// The text of a parameter.
    pub fn text(&self, name: &str) -> Option<&str> {
        self.param(name)?.attr("value")
    }
    /// The number of a parameter.
    pub fn num(&self, name: &str) -> Option<f64> {
        self.text(name).and_then(number)
    }
    /// This parameter's value scaled to 0..1 by its own range (ValueRange), when it has one.
    pub fn unit(&self) -> f64 {
        let v = self.attr_num("value").unwrap_or(0.0);
        match self.kid("ValueRange").and_then(|r| Some((r.attr_num("min")?, r.attr_num("max")?))) {
            Some((lo, hi)) if hi > lo => (v - lo) / (hi - lo),
            _ => v,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_attributes_nesting_self_closing_tags_and_entities() {
        let r = parse("<?xml version=\"1.0\"?><!-- c > --><A name=\"x &amp; y > &#65;&#x42; &no;\"><B v=\"1\"/>text<B v='2'><C/></B></A>").unwrap();
        assert_eq!((&*r.tag, r.attr("name")), ("A", Some("x & y > AB &no;")));
        assert_eq!(r.kids("B").map(|b| b.attr("v").unwrap()).collect::<Vec<_>>(), ["1", "2"]);
        assert!(r.children[1].kid("C").is_some());
        assert_eq!(["12.5px", " -3e2", "7e", "-", "x", "1.2.3"].map(number), [Some(12.5), Some(-300.0), Some(7.0), None, None, Some(1.2)]);
    }
}
