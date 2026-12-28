//! The words that tell what a line is about. In small letters, each list in one place.

/// Words or phrases, with "|" between them.
#[derive(Clone, Copy)]
pub(super) struct List(pub(super) &'static str);

impl List {
    pub(super) fn all(self) -> impl Iterator<Item = &'static str> {
        self.0.split('|')
    }
    pub(super) fn has(self, word: &str) -> bool {
        self.all().any(|w| w == word)
    }
    /// `text` starts with one of them, as whole words.
    pub(super) fn starts(self, text: &str) -> bool {
        let text = text.trim().to_lowercase();
        self.all().any(|w| {
            let rest = text.strip_prefix(w);
            rest.is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()))
        })
    }
    /// One of them stands anywhere in `text`.
    pub(super) fn is_in(self, text: &str) -> bool {
        self.all().any(|w| text.contains(w))
    }
}

// ---- balances ----
pub(super) const BALANCE: List = List("balance|bal|saldo|solde|kontostand|الرصيد|رصيد");
pub(super) const START: List = List(
    "opening|previous|starting|beginning|start|prior|old|last|initial|anterior|inicial|\
     ancien|الافتتاحي|السابق",
);
pub(super) const END: List = List("closing|close|new|ending|end|final|nouveau|الختامي");
pub(super) const CARRIED: List = List("b/f|b/d|bf|c/f|c/d|cf|brought|carried|forward|fwd");
pub(super) const NOW: List =
    List("current|cleared|due|dues|outstanding|owed|owing|payable|today|now");
/// Words that change nothing about which balance it is.
pub(super) const PLAIN: List = List(
    "the|on|as|at|of|in|to|for|your|is|a|and|from|this|account|statement|total|ledger|book|\
     next|page|period|day|date|business|amount|savings|checking|personal|card|cr|dr|rs|was|by",
);
/// Balances of another kind.
pub(super) const OTHER_BALANCE: List = List(
    "minimum|min|average|avg|available|daily|monthly|reward|rewards|point|points|pending|\
     overdraft|limit|required|interest|apr|rate|subject|lowest|highest|low|high|pot|pots|\
     transfer|transfers|credits|uncollected|fee",
);
// ---- pages ----
pub(super) const PAGE: List = List("page|pag|pg|p|página|pagina|seite|sheet");
/// At the end of the last page: there is one more.
pub(super) const GOES_ON: List = List(
    "continued on next page|continued on the next page|continued on page|continued overleaf|\
     continues on next page|continues on the next page|continues overleaf",
);
/// On the first page: there is one before it.
pub(super) const COMES_FROM: List = List(
    "continued from previous page|continued from the previous page|continued from page|\
     brought forward from previous page",
);
// ---- sums ----
pub(super) const TOTAL: List = List("total|totals|subtotal|sum|turnover");
pub(super) const TOTALS: List =
    List("total|totals|sub total|subtotal|grand total|transaction total");
/// With other words behind "Total" it can be the name of a shop.
pub(super) const SUMMED: List = List(
    "total|totals|sub|subtotal|grand|transaction|transactions|amount|deposits|withdrawals|\
     debits|credits|debit|credit|payments|purchases|charges|fees|fee|interest|checks|cheques|\
     additions|subtractions|paid|in|out|received|money|spent|electronic|atm|card|service|\
     adjustments|advances|cash|customer|balance|due|period|month|page|day|daily|year|date|statement|\
     account|number|no|and|other|of|for|this|the|to|new|current|charged|billing|net|turnover|refunds",
);
/// Never a payment, even without a date where dates are printed only once a day.
pub(super) const SUMS: List = List(
    "page total|daily total|weekly total|monthly total|account total|running total|\
     balance as of|balance as at|balance as on|balance at|balance on|ledger balance|\
     available balance|current balance|cleared balance|book balance|account balance|\
     statement balance|outstanding balance|minimum balance|average balance",
);
/// Payments that didn't happen, or not yet.
pub(super) const NOT_BOOKED: List = List(
    "pending|scheduled|upcoming|on hold|in progress|not posted|processing|authorised|\
     authorized|umsatz vorgemerkt|vorgemerkt",
);
/// Never paid.
pub(super) const CANCELLED: List = List(
    "refused|expired|cancelled|canceled|declined|failed|rejected|reverted|voided|void|\
     not completed|not processed|unsuccessful",
);
/// They say what kind of payment it is, and not with whom.
pub(super) const KINDS: List = List(
    "debit|credit|dr|cr|d|c|in|out|payment|purchase|sale|transfer|withdrawal|deposit|fee|charge|\
     interest|refund|reversal|pos|atm|ach|card|cash|cheque|check|direct|standing|order|bill|\
     online|other|transaction",
);
/// Paid, and maybe paid back: only the balances or the user know what is left.
pub(super) const TAKEN_BACK: List =
    List("reversed|refunded|partially refunded|returned|charged back|chargeback|disputed");
pub(super) const BOOKED: List = List(
    "booked|posted|completed|complete|settled|cleared|success|successful|processed|executed|\
     paid|done|ok|umsatz gebucht|gebucht",
);
/// Words for an amount that is no payment and no balance.
pub(super) const NO_PAYMENT: List = List(
    "limit|limits|minimum|dues|available|average|points|reward|rewards|rate|rates|apr|aer|ear|\
     overdraft",
);
pub(super) const NO_PAYMENT_PHRASES: List =
    List("up to|credit line|line of credit|payment due|past due|due date|amount due");
/// Collected, and no money.
pub(super) const POINTS: List = List("points|reward|miles");
/// Words of a line that is about the whole statement, and those that say nothing else.
pub(super) const PERIOD_WORDS: List = List(
    "statement|period|transaction|transactions|activity|opening|closing|open|close|billing|cycle|\
     período|periodo|extrato|extracto|kontoauszug|zeitraum|période|relevé",
);
pub(super) const SMALL_WORDS: List = List(
    "from|to|for|the|of|between|and|your|date|dates|range|account|current|checking|savings|\
     card|credit|through|until|till|thru|de|a|al|du|au|vom|bis|até|hasta|summary|st|nd|rd|th",
);
/// About the file itself.
pub(super) const MADE: List =
    List("generated on|generated by|printed on|printed by|created on|downloaded on");
/// How short lines below a table begin.
pub(super) const BELOW: List = List(
    "|end|page|total|totals|note|notes|generated|printed|created|statement|copyright|\
     disclaimer|thank",
);
/// The currencies of the first countries, and those their banks charge most often.
pub(super) const CURRENCIES: List = List(
    "USD|EUR|GBP|INR|AED|SAR|KWD|BHD|QAR|OMR|CAD|AUD|NZD|CHF|SEK|NOK|DKK|PLN|CZK|HUF|JPY|CNY|\
     HKD|SGD|THB|MYR|IDR|PHP|PKR|BDT|LKR|NPR|EGP|JOD|TRY|ZAR|BRL|MXN|ILS|KRW|TWD|VND",
);
/// Around the payments of a card.
pub(super) const CARD: List = List(
    "minimum payment|minimum amount due|payment due|total dues|total amount due|credit limit|\
     credit card statement|available credit",
);
pub(super) const CARD_TITLES: List =
    List("credit card|card number|card no|card ending|card account|new purchases");
/// What a bank calls its own accounts.
pub(super) const ACCOUNT_KINDS: List = List("current|saving|checking|deposit|pocket|account|vault");
/// Printed balances are what is owed.
pub(super) const OWED: List =
    List("billing cycle|purchases|cash advances|you owe|owed|owing|new charges|statement balance");
/// Around the payments of a bank account.
pub(super) const BANK: List = List("current account|checking|savings account|overdraft|sort code");
pub(super) const IN_HEADINGS: List = List(
    "deposits|deposits and additions|deposits and other additions|deposits and other credits|\
     deposits and credits|deposits/credits|electronic deposits|other deposits|credits|\
     other credits|payments and credits|payments and other credits|\
     payments, credits and adjustments|payments received|money in|paid in",
);
pub(super) const OUT_HEADINGS: List = List(
    "withdrawals|withdrawals and debits|withdrawals and other debits|\
     withdrawals and other subtractions|electronic withdrawals|\
     atm and debit card withdrawals|other withdrawals|withdrawals/debits|debits|other debits|\
     checks|checks paid|fees|fees and interest charged|service fees|other fees|fees charged|purchases|\
     purchases and adjustments|purchases and other charges|cash advances|interest charged|\
     purchase|money out|paid out",
);
/// Any words of these, with one that says the direction: "ATM & Debit Card Withdrawals".
pub(super) const IN_SUMS: List = List("deposits|additions|credits|refunds");
pub(super) const OUT_SUMS: List =
    List("withdrawals|deductions|debits|purchases|subtractions|checks|cheques|fees");
pub(super) const HEADING_WORDS: List = List(
    "and|other|electronic|online|banking|bank|atm|pos|debit|card|cards|check|customer|direct|\
     cash|teller|counter|branch|mobile|service|miscellaneous|transactions|payments|paid",
);
/// Above interest and fees, which are of the last day if no other is printed.
pub(super) const CHARGE_HEADINGS: List = List("interest|fees");
pub(super) const LATER_HEADINGS: List = List(
    "pending|reverted|upcoming|scheduled|pending transactions|pending payments|pending purchases|pending charges|\
     pending authorisations|pending authorizations|upcoming payments|upcoming transactions|\
     scheduled payments|scheduled transactions|future payments|future instalments|\
     upcoming instalments|transactions not yet posted",
);
pub(super) const OTHER_HEADINGS: List = List(
    "interest rates|interest rate|interest charge calculation|schedule of charges|schedule of fees|\
     emi details|emi summary|loan details|instalment details|exchange rates|\
     instalment plans|instalment plan summary",
);
/// Balances of each day follow.
pub(super) const DAILY_HEADINGS: List = List(
    "daily balance|daily balances|\
     daily balance summary|daily balance detail|daily ending balance|daily ending balances|daily ledger balances",
);
/// Booked payments follow: any section before ends here.
pub(super) const BOOKED_HEADINGS: List = List(
    "posted transactions|account transactions|posted|completed transactions|completed|transactions|\
     booked transactions|cleared transactions|recent transactions|account activity|\
     transaction history|transaction details|your transactions",
);
