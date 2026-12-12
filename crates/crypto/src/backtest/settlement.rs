//! Prices and base quantities have 8 decimal places. Cash and notionals
//! are integer units of the configured quote precision. Two u64 operands
//! always multiply exactly in u128; every narrowing conversion is checked.
use super::{Decimal, Side, SimulationConfig, Trade};
use anyhow::{Context, Result, ensure};

const BPS: u128 = 10_000;

pub(super) struct Rules {
    pub initial_cash: u64,
    quote_step: u128,
    lot: u64,
    allocation: u128,
    fee: u128,
    slip: u128,
}

impl Rules {
    pub fn new(config: &SimulationConfig) -> Result<Self> {
        ensure!(
            config.quote_decimals <= 8,
            "quote precision must be 0 to 8 decimal places"
        );
        ensure!(
            config.quote_asset != "INR" || config.quote_decimals == 2,
            "INR cash must settle in paise"
        );
        ensure!(
            (1..=10_000).contains(&config.allocation_bps),
            "allocation must be in 1..=10000 bps"
        );
        ensure!(
            config.fee_bps < 10_000 && config.slippage_bps < 10_000,
            "fees and slippage must be below 10000 bps"
        );
        let quote_step = 10_u128.pow(8 - u32::from(config.quote_decimals));
        let cash = config.initial_cash.atoms();
        ensure!(
            cash > 0 && cash.is_multiple_of(quote_step),
            "cash must be positive and match quote precision"
        );
        let lot =
            u64::try_from(config.lot_size.atoms()).context("base lot exceeds u64 atom range")?;
        ensure!(lot > 0, "base lot must be positive");
        Ok(Self {
            initial_cash: u64::try_from(cash / quote_step)
                .context("cash exceeds u64 settlement range")?,
            quote_step,
            lot,
            allocation: config.allocation_bps.into(),
            fee: config.fee_bps.into(),
            slip: config.slippage_bps.into(),
        })
    }

    pub fn quote(&self, units: u64) -> Decimal {
        Decimal::from_atoms(u128::from(units) * self.quote_step)
    }

    fn fill(&self, open: u64, side: Side) -> Result<u64> {
        let price = u128::from(open);
        let adjusted = match side {
            Side::Buy => (price * (BPS + self.slip)).div_ceil(BPS),
            Side::Sell => price * (BPS - self.slip) / BPS,
        };
        ensure!(adjusted > 0, "slippage leaves a price below one quote atom");
        u64::try_from(adjusted).context("adjusted price overflow")
    }

    /// The largest multiple that fits the allocated cash *including* its
    /// rounded-up fee. All divisions floor here; no search or approximations.
    fn size(&self, cash: u64, price: u64) -> Result<u64> {
        let budget = u128::from(cash) * self.allocation / BPS;
        // gross + ceil(gross * fee / BPS) <= budget iff
        // gross <= floor(budget * BPS / (BPS + fee)).
        let gross_cap = budget * BPS / (BPS + self.fee);
        // ceil(price * qty / (10^8 * step)) <= gross_cap iff
        // qty <= floor(gross_cap * 10^8 * step / price).
        // gross_cap <= u64::MAX; the combined scale is at most 10^16.
        let atoms = gross_cap * Decimal::SCALE * self.quote_step / u128::from(price);
        let lot = u128::from(self.lot);
        u64::try_from(atoms / lot * lot).context("position exceeds u64 base atom range")
    }

    fn value(&self, price: u64, quantity: u64, side: Side) -> Result<u64> {
        let product = u128::from(price) * u128::from(quantity);
        let divisor = Decimal::SCALE * self.quote_step;
        let units = match side {
            Side::Buy => product.div_ceil(divisor),
            Side::Sell => product / divisor,
        };
        u64::try_from(units).context("notional exceeds u64 settlement range")
    }
}

pub(super) struct Account {
    pub cash: u64,
    pub quantity: u64,
    pub turnover: u64,
    pub fees: u64,
    pub slippage: u64,
}

impl Account {
    pub fn new(rules: &Rules) -> Self {
        Self {
            cash: rules.initial_cash,
            quantity: 0,
            turnover: 0,
            fees: 0,
            slippage: 0,
        }
    }

    pub fn mark(&self, rules: &Rules, close: i64) -> Result<u64> {
        let value = rules.value(close.try_into()?, self.quantity, Side::Sell)?;
        self.cash
            .checked_add(value)
            .context("close equity overflow")
    }

    pub fn execute(
        &mut self,
        rules: &Rules,
        side: Side,
        signal_date: &str,
        date: &str,
        open: i64,
    ) -> Result<Option<Trade>> {
        let open: u64 = open.try_into()?;
        let fill = rules.fill(open, side)?;
        let quantity = match side {
            Side::Buy => rules.size(self.cash, fill)?,
            Side::Sell => self.quantity,
        };
        if quantity == 0 {
            return Ok(None);
        }
        let gross = rules.value(fill, quantity, side)?;
        ensure!(
            gross > 0,
            "fill settles below one quote unit; use a finer settlement precision"
        );
        let reference = rules.value(open, quantity, side)?;
        let slip = gross.abs_diff(reference);
        let fee = u64::try_from((u128::from(gross) * rules.fee).div_ceil(BPS))?;
        self.cash = match side {
            Side::Buy => self
                .cash
                .checked_sub(gross)
                .and_then(|n| n.checked_sub(fee))
                .context("insufficient cash")?,
            Side::Sell => {
                let proceeds = gross
                    .checked_sub(fee)
                    .context("fee exceeds sale proceeds")?;
                self.cash
                    .checked_add(proceeds)
                    .context("sale proceeds overflow")?
            }
        };
        self.quantity = if side == Side::Buy { quantity } else { 0 };
        self.turnover = self
            .turnover
            .checked_add(gross)
            .context("turnover overflow")?;
        self.fees = self.fees.checked_add(fee).context("fees overflow")?;
        self.slippage = self
            .slippage
            .checked_add(slip)
            .context("slippage overflow")?;
        Ok(Some(Trade {
            signal_date: signal_date.to_owned(),
            date: date.to_owned(),
            side,
            quantity: Decimal::from_atoms(quantity.into()),
            open: Decimal::from_atoms(open.into()),
            fill: Decimal::from_atoms(fill.into()),
            gross: rules.quote(gross),
            fee: rules.quote(fee),
            slippage: rules.quote(slip),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_form_sizing_matches_independent_lot_enumeration() -> Result<()> {
        // Two-decimal cash: one quote cent equals 10^6 quote atoms.
        // Enumerate until one additional lot would breach the cash budget,
        // independent of the production sizing and settlement functions.
        for lot in [1_000_000_u64, 3_300_000, 100_000_000] {
            for allocation in [1_u128, 2_500, 7_777, 10_000] {
                for fee in [0_u128, 1, 75, 9_999] {
                    let rules = Rules {
                        initial_cash: 1,
                        quote_step: 1_000_000,
                        lot,
                        allocation,
                        fee,
                        slip: 0,
                    };
                    for price in [14_285_717_u64, 100_000_000, 111_111_111, 240_000_001] {
                        for cash in 1_u64..=64 {
                            let budget = u128::from(cash) * allocation / 10_000;
                            let mut qty = 0;
                            loop {
                                let product = u128::from(price) * u128::from(qty + lot);
                                let gross = product.div_ceil(100_000_000_000_000);
                                let cost = gross + (gross * fee).div_ceil(10_000);
                                if cost > budget {
                                    break;
                                }
                                qty += lot;
                            }
                            assert_eq!(rules.size(cash, price)?, qty);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
