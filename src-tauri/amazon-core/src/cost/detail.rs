//! 明细与计算共用同一个数值，合成费用时只合并实际操作数的参数版本。
use std::rc::Rc;

use rust_decimal::Decimal;
use serde::{de::DeserializeOwned, Deserialize};

use crate::{
    exchange_rate_key, BreakdownLine, CoreError, Currency, Money, ParamKey, ParamRef, ParamSnapshot,
};

pub(crate) type Result<T> = std::result::Result<T, CoreError>;

pub(crate) fn invalid(field: &str, reason: &str) -> CoreError {
    CoreError::InvalidInput {
        field: field.into(),
        reason: reason.into(),
    }
}

pub(crate) fn bad(reference: &ParamRef, reason: &str) -> CoreError {
    CoreError::InvalidParamValue {
        key: reference.key.clone(),
        reason: reason.into(),
    }
}

pub(crate) fn checked(value: Option<Decimal>) -> Result<Decimal> {
    value.ok_or_else(|| invalid("cost", "运算超出定点范围或除数为零"))
}

/// JSON 中的费用、费率和档位边界只接受非负的十进制字符串，避免经由浮点数。
#[derive(Clone, Copy, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(try_from = "String")]
pub(crate) struct Rate(pub Decimal);

impl TryFrom<String> for Rate {
    type Error = &'static str;
    fn try_from(s: String) -> std::result::Result<Self, Self::Error> {
        Decimal::from_str_exact(&s)
            .ok()
            .filter(|n| *n >= Decimal::ZERO)
            .map(Self)
            .ok_or("应为非负十进制数")
    }
}

pub(crate) fn table<T: DeserializeOwned>(
    params: &ParamSnapshot,
    table: &str,
    key: &str,
) -> Result<(T, ParamRef)> {
    let (json, reference) = params.json(&ParamKey::new(table, key))?;
    let value = T::deserialize(json).map_err(|_| {
        bad(
            &reference,
            "表结构或字段类型错误，金额、费率和档位边界须使用非负十进制字符串",
        )
    })?;
    Ok((value, reference))
}

pub(crate) fn ascending<T, K: Ord>(rows: &[T], key: impl Fn(&T) -> K) -> bool {
    rows.windows(2).all(|pair| key(&pair[0]) < key(&pair[1]))
}

#[derive(Clone)]
pub(crate) struct Figure {
    pub value: Decimal,
    /// 每步运算都要合并，只共享引用，写进明细时才复制。
    pub refs: Vec<Rc<ParamRef>>,
}

impl Figure {
    pub fn input(value: impl Into<Decimal>) -> Self {
        Self {
            value: value.into(),
            refs: Vec::new(),
        }
    }

    pub fn sourced(value: impl Into<Decimal>, source: &ParamRef) -> Self {
        Self {
            value: value.into(),
            refs: vec![Rc::new(source.clone())],
        }
    }

    pub fn with(mut self, sources: &[Rc<ParamRef>]) -> Self {
        for source in sources {
            if !self.refs.contains(source) {
                self.refs.push(source.clone());
            }
        }
        self
    }

    fn combine(&self, other: &Self, result: Option<Decimal>) -> Result<Self> {
        Ok(Self::input(checked(result)?)
            .with(&self.refs)
            .with(&other.refs))
    }

    pub fn plus(&self, rhs: &Self) -> Result<Self> {
        self.combine(rhs, self.value.checked_add(rhs.value))
    }

    pub fn minus(&self, rhs: &Self) -> Result<Self> {
        self.combine(rhs, self.value.checked_sub(rhs.value))
    }

    pub fn times(&self, rhs: &Self) -> Result<Self> {
        self.combine(rhs, self.value.checked_mul(rhs.value))
    }

    pub fn divided_by(&self, rhs: &Self) -> Result<Self> {
        self.combine(rhs, self.value.checked_div(rhs.value))
    }
}

pub(crate) fn number(params: &ParamSnapshot, key: ParamKey) -> Result<Figure> {
    let (value, source) = params.number(&key)?;
    if value < Decimal::ZERO {
        return Err(bad(&source, "不能为负数"));
    }
    Ok(Figure::sourced(value, &source))
}

pub(super) fn rule(params: &ParamSnapshot, key: &str) -> Result<Figure> {
    number(params, ParamKey::new("cost_rule", key))
}

pub(crate) fn fraction(params: &ParamSnapshot, table: &str, key: &str) -> Result<Figure> {
    let rate = number(params, ParamKey::new(table, key))?;
    if rate.value > Decimal::ONE {
        return Err(bad(&rate.refs[0], "比例不能大于 1"));
    }
    Ok(rate)
}

pub(crate) struct Detail {
    pub lines: Vec<BreakdownLine>,
    pub fx: Figure,
    quiet: bool,
}

impl Detail {
    pub fn new(params: &ParamSnapshot) -> Result<Self> {
        let fx = number(params, exchange_rate_key())?;
        if fx.value.is_zero() {
            return Err(bad(&fx.refs[0], "汇率必须为正"));
        }
        Ok(Self {
            lines: vec![],
            fx,
            quiet: false,
        })
    }

    /// 只要结果、不写明细，供大量试算使用。
    pub fn quiet(params: &ParamSnapshot) -> Result<Self> {
        Ok(Self {
            quiet: true,
            ..Self::new(params)?
        })
    }

    pub fn line(&mut self, item: impl Into<String>, n: &Figure, unit: &str) {
        if self.quiet {
            return;
        }
        self.lines.push(BreakdownLine {
            item: item.into(),
            value: n.value,
            unit: unit.into(),
            params: n.refs.iter().map(|r| ParamRef::clone(r)).collect(),
        });
    }

    /// 以原币输出，另一币种只在明细里换算，不参与后续运算。
    pub fn money(&mut self, item: &str, n: &Figure, currency: Currency) -> Result<Money> {
        self.line(item, n, &currency.to_string());
        match currency {
            Currency::Usd => self.line(format!("{item}，结果 × 汇率"), &n.times(&self.fx)?, "CNY"),
            Currency::Cny => self.line(
                format!("{item}，结果 ÷ 汇率"),
                &n.divided_by(&self.fx)?,
                "USD",
            ),
        }
        Ok(Money::new(n.value, currency))
    }
}
