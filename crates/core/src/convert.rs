//! Units and money in search: `5 кг в фунтах`, `10 miles to km`, `100$ в тенге`, `72 f`.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Length,
    Mass,
    Warmth,
    Volume,
    Speed,
    Area,
    Data,
    Time,
}
use Kind::*;

struct Unit {
    kind: Kind,
    /// How many of the first unit of its kind it is.
    size: f64,
    /// What it is called in the answer, and what it is turned into when nobody says.
    sign: &'static str,
    to: &'static str,
    names: &'static str,
}
const fn u(kind: Kind, size: f64, sign: &'static str, to: &'static str, names: &'static str) -> Unit {
    Unit { kind, size, sign, to, names }
}
/// Words of Russian end in many ways, so a name with `*` is only its beginning.
const UNITS: &[Unit] = &[
    u(Length, 0.001, "mm", "in", "mm мм миллиметр*"),
    u(Length, 0.01, "cm", "in", "cm см сантиметр*"),
    u(Length, 1.0, "m", "ft", "m meter meters metre metres м метр метра метров метры метрах"),
    u(Length, 1000.0, "km", "mi", "km км километр* kilometer* kilometre*"),
    u(Length, 0.0254, "in", "cm", "in inch inches \" дюйм*"),
    u(Length, 0.3048, "ft", "m", "ft foot feet фут фута футов футы футах"),
    u(Length, 0.9144, "yd", "m", "yd yard yards ярд*"),
    u(Length, 1609.344, "mi", "km", "mi mile miles миля мили миль милях"),
    u(Mass, 0.001, "g", "oz", "g gram grams г гр грамм*"),
    u(Mass, 1.0, "kg", "lb", "kg кг kilo kilos килограмм* kilogram*"),
    u(Mass, 1000.0, "t", "kg", "t ton tons tonne tonnes т тонн*"),
    u(Mass, 0.45359237, "lb", "kg", "lb lbs pound pounds фунт*"),
    u(Mass, 0.028349523125, "oz", "g", "oz ounce ounces унци*"),
    u(Warmth, 1.0, "°C", "°F", "c °c celsius цельси*"),
    u(Warmth, 1.8, "°F", "°C", "f °f fahrenheit фаренгейт*"),
    u(Volume, 0.001, "ml", "oz", "ml мл миллилитр*"),
    u(Volume, 1.0, "l", "gal", "l liter liters litre litres л литр литра литров литры литрах"),
    u(Volume, 3.785411784, "gal", "l", "gal gallon gallons галлон*"),
    u(Speed, 1.0, "km/h", "mph", "km/h kmh kph км/ч кмч"),
    u(Speed, 1.609344, "mph", "km/h", "mph миль/ч"),
    u(Speed, 3.6, "m/s", "km/h", "m/s м/с"),
    u(Area, 1.0, "m²", "ft²", "m2 m² м2 м² sqm"),
    u(Area, 0.09290304, "ft²", "m²", "ft2 ft² sqft"),
    u(Area, 100.0, "a", "m²", "сотка сотки соток сотках"),
    u(Area, 10_000.0, "ha", "m²", "ha га гектар* hectare hectares"),
    u(Data, 1.0, "KB", "MB", "kb кб"),
    u(Data, 1024.0, "MB", "GB", "mb мб мегабайт*"),
    u(Data, 1_048_576.0, "GB", "MB", "gb гб гигабайт*"),
    u(Data, 1_073_741_824.0, "TB", "GB", "tb тб терабайт*"),
    u(Time, 1.0, "s", "min", "s sec second seconds с сек секунд*"),
    u(Time, 60.0, "min", "h", "min mins minute minutes мин минут*"),
    u(Time, 3600.0, "h", "min", "h hour hours ч час часа часов часы часах"),
    u(Time, 86_400.0, "d", "h", "d day days день дня дней дни днях"),
];
/// The money people here ask for by name; every other kind goes by its three letters.
const MONEY: &[(&str, &str)] = &[
    ("USD", "$ dollar dollars доллар* бакс*"),
    ("EUR", "€ euro euros евро"),
    ("KZT", "₸ тг тенге теңге tenge"),
    ("RUB", "₽ руб рубл* ruble rubles"),
    ("GBP", "£"),
    ("CNY", "¥ юан* yuan"),
    ("KGS", "сом сома сомов сомах"),
    ("UZS", "сум сума сумов сумах"),
    ("TRY", "₺ лир*"),
    ("KRW", "₩ вон воны вонах"),
];

fn named(names: &str, word: &str) -> bool {
    names.split(' ').any(|n| n.strip_suffix('*').map_or(n == word, |n| word.starts_with(n)))
}
fn unit(word: &str) -> Option<&'static Unit> {
    UNITS.iter().find(|u| named(u.names, word) || u.sign.to_lowercase() == word)
}
/// `USD` for `usd`, `$` and `долларов`. Three letters may turn out to be no money at all.
fn money(word: &str) -> Option<String> {
    let known = MONEY.iter().find(|m| named(m.1, word)).map(|m| m.0.to_string());
    known.or_else(|| (word.len() == 3 && word.bytes().all(|b| b.is_ascii_alphabetic())).then(|| word.to_uppercase()))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// The answer, and its unit.
    Unit(f64, &'static str),
    /// How much, of which, and in which money if that was said.
    Money(f64, String, Option<String>),
}

/// What is to be converted. `comma`: decimals are written with one.
pub fn read(text: &str, comma: bool) -> Option<Ask> {
    let t = text.trim().to_lowercase();
    // `$100` is written the other way round.
    let (t, sign) = match t.chars().next().filter(|c| "$€₸₽£¥₺₩".contains(*c)) {
        Some(c) => (t[c.len_utf8()..].trim().to_string(), Some(c)),
        None => (t, None),
    };
    let end = t.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | ' ' | '\u{a0}' | '-'))).unwrap_or(t.len());
    let digits: String = t[..end].chars().filter(|c| !c.is_whitespace()).collect();
    let digits = if comma { digits.replace(',', ".") } else { digits.replace(',', "") };
    let n = digits.parse::<f64>().ok().filter(|n| n.is_finite())?;
    let mut words: Vec<String> = t[end..].split_whitespace().map(str::to_string).collect();
    if let Some(c) = sign {
        words.insert(0, c.to_string());
    }
    let from = words.first()?.trim_end_matches('.').to_string();
    let to = match &words[1..] {
        [] => None,
        [w] => Some(w),
        // `5 in in cm` is an inch, and so is `5 in to cm`.
        [between, w] if ["in", "to", "в", "to:", "=", "->", "на"].contains(&between.as_str()) => Some(w),
        _ => return None,
    };
    if let Some(a) = unit(&from) {
        let b = match to {
            Some(w) => unit(w).filter(|b| b.kind == a.kind)?,
            None => unit(&a.to.to_lowercase()).filter(|b| b.kind == a.kind)?,
        };
        let v = match (a.sign, b.sign) {
            ("°C", "°F") => n * 1.8 + 32.0,
            ("°F", "°C") => (n - 32.0) / 1.8,
            _ => n * a.size / b.size,
        };
        return Some(Ask::Unit(v, b.sign));
    }
    let to = match to {
        Some(w) => Some(money(w)?),
        None => None,
    };
    Some(Ask::Money(n, money(&from)?, to))
}

/// How much of each money one dollar is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rates {
    /// When they were asked for, in seconds since 1970.
    pub at: i64,
    pub rates: BTreeMap<String, f64>,
}
impl Rates {
    /// The answer of open.er-api.com.
    pub fn parse(json: &str, at: i64) -> Option<Rates> {
        let mut r: Rates = serde_json::from_str(json).ok()?;
        r.rates.retain(|k, v| k.len() == 3 && v.is_finite() && *v > 0.0);
        r.at = at;
        r.rates.contains_key("USD").then_some(r)
    }
    pub fn convert(&self, n: f64, from: &str, to: &str) -> Option<f64> {
        Some(n / self.rates.get(from)? * self.rates.get(to)?)
    }
}
/// Four digits that matter are enough for a glance: `1234.57`, `0.001235`.
pub fn round(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    let places = (3 - v.abs().log10().floor() as i32).max(2);
    let k = 10f64.powi(places.min(12));
    (v * k).round() / k
}

#[cfg(test)]
mod tests {
    use super::*;
    fn is(text: &str, v: f64, sign: &str) {
        match read(text, false) {
            Some(Ask::Unit(a, s)) => assert_eq!((round(a), s), (v, sign), "{text}"),
            other => panic!("{text}: {other:?}"),
        }
    }
    #[test]
    fn units() {
        is("5 кг в фунтах", 11.02, "lb");
        is("10 miles to km", 16.09, "km");
        is("10 миль", 16.09, "km");
        is("72 f", 22.22, "°C");
        is("-40 c in f", -40.0, "°F");
        is("6 футов в см", 182.88, "cm");
        is("5 in in cm", 12.7, "cm");
        is("5in cm", 12.7, "cm");
        is("90 мин в часах", 1.5, "h");
        is("100 км/ч в м/с", 27.78, "m/s");
        is("6 соток в м2", 600.0, "m²");
        is("2 гб в мб", 2048.0, "MB");
        is("1 500 m in km", 1.5, "km");
        for no in ["5", "кг", "5 кг в км", "5 apples", "5 кг и ещё 3", "2+2", "report 5 kg", "1.2.3 kg"] {
            assert_eq!(read(no, false), None, "{no}");
        }
        assert_eq!(read("1,5 kg in g", true), Some(Ask::Unit(1500.0, "g")));
    }
    #[test]
    fn every_unit_has_an_answer_of_its_own() {
        for u in UNITS.iter().filter(|u| u.sign != "ml") {
            assert!(matches!(read(&format!("3 {}", u.sign), false), Some(Ask::Unit(..))), "{}", u.sign);
        }
    }
    #[test]
    fn money_by_sign_name_and_letters() {
        let ask = |n, a: &str, b: Option<&str>| Some(Ask::Money(n, a.into(), b.map(String::from)));
        assert_eq!(read("100$ в тенге", false), ask(100.0, "USD", Some("KZT")));
        assert_eq!(read("$100", false), ask(100.0, "USD", None));
        assert_eq!(read("5000 тг в рублях", false), ask(5000.0, "KZT", Some("RUB")));
        assert_eq!(read("20 eur usd", false), ask(20.0, "EUR", Some("USD")));
        assert_eq!(read("20 долларов", false), ask(20.0, "USD", None));
    }
    #[test]
    fn rates() {
        let r = Rates::parse(r#"{"result":"success","rates":{"USD":1,"KZT":500.0,"EUR":0.8,"BAD":0}}"#, 7).unwrap();
        assert_eq!((r.convert(10.0, "USD", "KZT"), r.convert(8.0, "EUR", "KZT"), r.at), (Some(5000.0), Some(5000.0), 7));
        assert_eq!((r.convert(1.0, "USD", "XYZ"), r.convert(1.0, "BAD", "USD")), (None, None));
        assert!(Rates::parse("{}", 0).is_none() && Rates::parse("<html>", 0).is_none());
        assert_eq!([1234.5678, 0.0012349, 0.0].map(round), [1234.57, 0.001235, 0.0]);
    }
}
