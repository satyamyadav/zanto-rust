-- A database of version 1, made by its last code (8da0910) with invented data (test input only).
-- Only the first rows of fin_changes are kept.
/* WARNING: Script requires that SQLITE_DBCONFIG_DEFENSIVE be disabled */
CREATE TABLE fin_categories (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace  TEXT NOT NULL,
    parent_id  INTEGER REFERENCES fin_categories(id),
    name       TEXT NOT NULL,
    type       TEXT NOT NULL CHECK(type IN ('income','expense')),
    UNIQUE(workspace, name)
);
INSERT INTO fin_categories VALUES(1,'/ws',NULL,'groceries','expense');
INSERT INTO fin_categories VALUES(2,'/ws',NULL,'dining','expense');
INSERT INTO fin_categories VALUES(3,'/ws',NULL,'transport','expense');
INSERT INTO fin_categories VALUES(4,'/ws',NULL,'utilities','expense');
INSERT INTO fin_categories VALUES(5,'/ws',NULL,'rent','expense');
INSERT INTO fin_categories VALUES(6,'/ws',NULL,'entertainment','expense');
INSERT INTO fin_categories VALUES(7,'/ws',NULL,'other','expense');
INSERT INTO fin_categories VALUES(8,'/ws',NULL,'income','income');
INSERT INTO fin_categories VALUES(9,'/ws',NULL,'shopping','expense');
INSERT INTO fin_categories VALUES(10,'/ws',NULL,'insurance','expense');
CREATE TABLE fin_accounts (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace     TEXT NOT NULL,
    name          TEXT NOT NULL,
    type          TEXT NOT NULL CHECK(type IN ('checking','savings','credit','cash','investment')),
    currency      TEXT NOT NULL,
    opening_minor INTEGER NOT NULL DEFAULT 0,
    opening_date  TEXT,
    UNIQUE(workspace, name)
);
INSERT INTO fin_accounts VALUES(1,'/ws','Everyday Account','checking','USD',880867,'2026-10-01');
INSERT INTO fin_accounts VALUES(2,'/ws','Credit Card','credit','USD',-41235,NULL);
INSERT INTO fin_accounts VALUES(3,'/ws','Savings Account','savings','USD',150000,NULL);
INSERT INTO fin_accounts VALUES(4,'/ws','Wallet','cash','USD',0,NULL);
INSERT INTO fin_accounts VALUES(5,'/ws','Euro account','checking','EUR',25000,NULL);
CREATE TABLE fin_transfers (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace     TEXT NOT NULL,
    transfer_date TEXT NOT NULL CHECK(transfer_date IS date(transfer_date))
);
INSERT INTO fin_transfers VALUES(1,'/ws','2026-12-03');
CREATE TABLE fin_transactions (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace        TEXT NOT NULL,
    account_id       INTEGER NOT NULL REFERENCES fin_accounts(id),
    category_id      INTEGER REFERENCES fin_categories(id),
    transfer_id      INTEGER REFERENCES fin_transfers(id),
    amount_minor     INTEGER NOT NULL CHECK(typeof(amount_minor) = 'integer' AND amount_minor > 0),
    direction        TEXT NOT NULL CHECK(direction IN ('in','out')),
    merchant         TEXT NOT NULL DEFAULT '',
    notes            TEXT NOT NULL DEFAULT '',
    transaction_date TEXT NOT NULL CHECK(transaction_date IS date(transaction_date)),
    source           TEXT NOT NULL DEFAULT 'manual' CHECK(source IN ('manual','import')),
    created_at       INTEGER NOT NULL
);
INSERT INTO fin_transactions VALUES(1,'/ws',1,1,NULL,4532,'out','Zorblat','weekly shop','2026-11-08','manual',1798375315);
INSERT INTO fin_transactions VALUES(2,'/ws',1,5,NULL,145000,'out','DIRECT DEBIT MOCKINGTON HOMES RENT','','2026-10-01','import',1798375315);
INSERT INTO fin_transactions VALUES(3,'/ws',1,2,NULL,481,'out','POS FIZZWOCK CAFE #0003 TESTVILLE','','2026-10-01','import',1798375315);
INSERT INTO fin_transactions VALUES(4,'/ws',1,NULL,NULL,2725,'out','POS SOCKWOMBLE CLOTHING #0039 TESTVILLE','','2026-10-04','import',1798375315);
INSERT INTO fin_transactions VALUES(5,'/ws',1,NULL,NULL,3685,'out','POS GLUGALOT FUEL #0039 TESTVILLE','','2026-10-05','import',1798375315);
INSERT INTO fin_transactions VALUES(6,'/ws',1,NULL,NULL,3145,'out','POS NOODLEFROG BISTRO #0023 TESTVILLE','','2026-10-08','import',1798375315);
INSERT INTO fin_transactions VALUES(7,'/ws',1,1,NULL,7179,'out','POS ZORBLAT MARKET #0001 TESTVILLE','','2026-10-10','import',1798375315);
INSERT INTO fin_transactions VALUES(8,'/ws',1,NULL,NULL,2419,'out','POS PICKLEMOOSE DINER #0002 TESTVILLE','','2026-10-10','import',1798375315);
INSERT INTO fin_transactions VALUES(9,'/ws',1,NULL,NULL,2260,'out','POS NOODLEFROG BISTRO #0032 TESTVILLE','','2026-10-11','import',1798375315);
INSERT INTO fin_transactions VALUES(10,'/ws',1,NULL,NULL,9191,'out','DIRECT DEBIT VOLTWICK ENERGY','','2026-10-12','import',1798375315);
INSERT INTO fin_transactions VALUES(11,'/ws',1,NULL,NULL,5852,'out','POS QX7 MERCH SVC #0027 TESTVILLE','','2026-10-13','import',1798375315);
INSERT INTO fin_transactions VALUES(12,'/ws',1,NULL,NULL,18600,'out','DIRECT DEBIT UMBRELLAPHANT INSURANCE','','2026-10-15','import',1798375315);
INSERT INTO fin_transactions VALUES(13,'/ws',1,NULL,NULL,1719,'out','POS NOODLEFROG BISTRO #0021 TESTVILLE','','2026-10-18','import',1798375315);
INSERT INTO fin_transactions VALUES(14,'/ws',1,NULL,NULL,4306,'out','POS QX7 MERCH SVC #0015 TESTVILLE','','2026-10-18','import',1798375315);
INSERT INTO fin_transactions VALUES(15,'/ws',1,NULL,NULL,69068,'out','CARD PAYMENT','','2026-10-20','import',1798375315);
INSERT INTO fin_transactions VALUES(16,'/ws',1,8,NULL,335000,'in','ZIBBLE WORKS PAYROLL','','2026-10-25','import',1798375315);
INSERT INTO fin_transactions VALUES(17,'/ws',1,NULL,NULL,40000,'out','TRANSFER TO SAVINGS','','2026-10-26','import',1798375315);
INSERT INTO fin_transactions VALUES(18,'/ws',1,2,NULL,1123,'out','POS FIZZWOCK CAFE #0029 TESTVILLE','','2026-10-26','import',1798375315);
INSERT INTO fin_transactions VALUES(19,'/ws',1,NULL,NULL,6077,'out','POS PRETENDLY FRESH #0017 TESTVILLE','','2026-10-28','import',1798375315);
INSERT INTO fin_transactions VALUES(20,'/ws',1,NULL,NULL,3213,'out','POS NOODLEFROG BISTRO #0039 TESTVILLE','','2026-10-30','import',1798375315);
INSERT INTO fin_transactions VALUES(21,'/ws',1,5,NULL,145000,'out','DIRECT DEBIT MOCKINGTON HOMES RENT','','2026-11-01','import',1798375315);
INSERT INTO fin_transactions VALUES(22,'/ws',1,NULL,NULL,3237,'out','POS GLUGALOT FUEL #0011 TESTVILLE','','2026-11-01','import',1798375315);
INSERT INTO fin_transactions VALUES(23,'/ws',1,NULL,NULL,632,'out','POS NOODLEFROG BISTRO #0039 TESTVILLE','','2026-11-02','import',1798375315);
INSERT INTO fin_transactions VALUES(24,'/ws',1,1,NULL,4973,'out','POS ZORBLAT MARKET #0035 TESTVILLE','','2026-11-03','import',1798375315);
INSERT INTO fin_transactions VALUES(25,'/ws',1,1,NULL,4532,'out','POS ZORBLAT MARKET #0040 TESTVILLE','','2026-11-07','import',1798375315);
INSERT INTO fin_transactions VALUES(26,'/ws',1,NULL,NULL,8534,'out','POS SPROCKLE HARDWARE #0014 TESTVILLE','','2026-11-08','import',1798375315);
INSERT INTO fin_transactions VALUES(27,'/ws',1,NULL,NULL,7896,'out','DIRECT DEBIT VOLTWICK ENERGY','','2026-11-12','import',1798375315);
INSERT INTO fin_transactions VALUES(28,'/ws',1,1,NULL,5562,'out','POS ZORBLAT MARKET #0028 TESTVILLE','','2026-11-13','import',1798375315);
INSERT INTO fin_transactions VALUES(29,'/ws',1,NULL,NULL,3634,'out','POS TRUNDLEBUS TICKETS #0006 TESTVILLE','','2026-11-14','import',1798375315);
INSERT INTO fin_transactions VALUES(30,'/ws',1,NULL,NULL,690,'out','POS TRUNDLEBUS TICKETS #0023 TESTVILLE','','2026-11-17','import',1798375315);
INSERT INTO fin_transactions VALUES(31,'/ws',1,NULL,NULL,764,'out','POS GLUGALOT FUEL #0012 TESTVILLE','','2026-11-17','import',1798375315);
INSERT INTO fin_transactions VALUES(32,'/ws',1,NULL,NULL,3721,'out','POS GLUGALOT FUEL #0024 TESTVILLE','','2026-11-18','import',1798375315);
INSERT INTO fin_transactions VALUES(33,'/ws',1,NULL,NULL,57181,'out','CARD PAYMENT','','2026-11-20','import',1798375315);
INSERT INTO fin_transactions VALUES(34,'/ws',1,NULL,NULL,7568,'out','POS PRETENDLY FRESH #0009 TESTVILLE','','2026-11-22','import',1798375315);
INSERT INTO fin_transactions VALUES(35,'/ws',1,NULL,NULL,2918,'out','POS TRUNDLEBUS TICKETS #0029 TESTVILLE','','2026-11-22','import',1798375315);
INSERT INTO fin_transactions VALUES(36,'/ws',1,1,NULL,8332,'out','POS ZORBLAT MARKET #0032 TESTVILLE','','2026-11-24','import',1798375315);
INSERT INTO fin_transactions VALUES(37,'/ws',1,8,NULL,335000,'in','ZIBBLE WORKS PAYROLL','','2026-11-25','import',1798375315);
INSERT INTO fin_transactions VALUES(38,'/ws',1,NULL,NULL,40000,'out','TRANSFER TO SAVINGS','','2026-11-26','import',1798375315);
INSERT INTO fin_transactions VALUES(39,'/ws',1,NULL,NULL,667,'out','POS PICKLEMOOSE DINER #0007 TESTVILLE','','2026-11-26','import',1798375315);
INSERT INTO fin_transactions VALUES(40,'/ws',1,NULL,NULL,4224,'out','POS PRETENDLY FRESH #0026 TESTVILLE','','2026-11-28','import',1798375315);
INSERT INTO fin_transactions VALUES(41,'/ws',1,1,NULL,1464,'out','POS ZORBLAT MARKET #0035 TESTVILLE','','2026-11-30','import',1798375315);
INSERT INTO fin_transactions VALUES(42,'/ws',1,NULL,NULL,1586,'out','POS GLUGALOT FUEL #0015 TESTVILLE','','2026-11-30','import',1798375315);
INSERT INTO fin_transactions VALUES(43,'/ws',2,1,NULL,1420,'out','QUIMBLE GROCER TESTVILLE','','2026-10-02','import',1798375315);
INSERT INTO fin_transactions VALUES(44,'/ws',2,NULL,NULL,1052,'out','TRUNDLEBUS TICKETS TESTVILLE','','2026-10-03','import',1798375315);
INSERT INTO fin_transactions VALUES(45,'/ws',2,1,NULL,1365,'out','ZORBLAT MARKET TESTVILLE','','2026-10-05','import',1798375315);
INSERT INTO fin_transactions VALUES(46,'/ws',2,NULL,NULL,2417,'out','WAFFLEGNOME BAKERY TESTVILLE','','2026-10-05','import',1798375315);
INSERT INTO fin_transactions VALUES(47,'/ws',2,NULL,NULL,1842,'out','TRUNDLEBUS TICKETS TESTVILLE','','2026-10-05','import',1798375315);
INSERT INTO fin_transactions VALUES(48,'/ws',2,2,NULL,1026,'out','FIZZWOCK CAFE TESTVILLE','','2026-10-06','import',1798375315);
INSERT INTO fin_transactions VALUES(49,'/ws',2,NULL,NULL,1549,'out','PLONKVID *4133','','2026-10-08','import',1798375315);
INSERT INTO fin_transactions VALUES(50,'/ws',2,1,NULL,2602,'out','QUIMBLE GROCER TESTVILLE','','2026-10-08','import',1798375315);
INSERT INTO fin_transactions VALUES(51,'/ws',2,NULL,NULL,1211,'out','GLUGALOT FUEL TESTVILLE','','2026-10-10','import',1798375315);
INSERT INTO fin_transactions VALUES(52,'/ws',2,NULL,NULL,3690,'out','PICKLEMOOSE DINER TESTVILLE','','2026-10-14','import',1798375315);
INSERT INTO fin_transactions VALUES(53,'/ws',2,NULL,NULL,3637,'out','GLUGALOT FUEL TESTVILLE','','2026-10-16','import',1798375315);
INSERT INTO fin_transactions VALUES(54,'/ws',2,NULL,NULL,999,'out','WUMBLESONG MUSIC','','2026-10-17','import',1798375315);
INSERT INTO fin_transactions VALUES(55,'/ws',2,NULL,NULL,7741,'out','BUMBLEPAGE BOOKS TESTVILLE','','2026-10-18','import',1798375315);
INSERT INTO fin_transactions VALUES(56,'/ws',2,NULL,NULL,4510,'out','PRETENDLY FRESH TESTVILLE','','2026-10-20','import',1798375315);
INSERT INTO fin_transactions VALUES(57,'/ws',2,7,NULL,69068,'in','PAYMENT RECEIVED THANK YOU','','2026-10-21','import',1798375315);
INSERT INTO fin_transactions VALUES(58,'/ws',2,NULL,NULL,4806,'out','SPROCKLE HARDWARE TESTVILLE','','2026-10-21','import',1798375315);
INSERT INTO fin_transactions VALUES(59,'/ws',2,NULL,NULL,2097,'out','PRETENDLY FRESH TESTVILLE','','2026-10-23','import',1798375315);
INSERT INTO fin_transactions VALUES(60,'/ws',2,NULL,NULL,6475,'out','PRETENDLY FRESH TESTVILLE','','2026-10-27','import',1798375315);
INSERT INTO fin_transactions VALUES(61,'/ws',2,NULL,NULL,3642,'out','NOODLEFROG BISTRO TESTVILLE','','2026-10-27','import',1798375315);
INSERT INTO fin_transactions VALUES(62,'/ws',2,NULL,NULL,1817,'out','BUMBLEPAGE BOOKS TESTVILLE','','2026-10-27','import',1798375315);
INSERT INTO fin_transactions VALUES(63,'/ws',2,1,NULL,4656,'out','QUIMBLE GROCER TESTVILLE','','2026-10-29','import',1798375315);
INSERT INTO fin_transactions VALUES(64,'/ws',2,NULL,NULL,2497,'out','PICKLEMOOSE DINER TESTVILLE','','2026-10-30','import',1798375315);
INSERT INTO fin_transactions VALUES(65,'/ws',2,NULL,NULL,3870,'in','REFUND BUMBLEPAGE BOOKS TESTVILLE','','2026-10-31','import',1798375315);
INSERT INTO fin_transactions VALUES(66,'/ws',1,NULL,1,4000,'out','','cash','2026-12-03','manual',1798375315);
INSERT INTO fin_transactions VALUES(67,'/ws',4,NULL,1,4000,'in','','cash','2026-12-03','manual',1798375315);
INSERT INTO fin_transactions VALUES(68,'/ws',4,NULL,NULL,650,'out','Corner kiosk','','2026-12-05','manual',1798375315);
INSERT INTO fin_transactions VALUES(69,'/ws',3,8,NULL,1200,'in','Interest','','2026-11-30','manual',1798375315);
INSERT INTO fin_transactions VALUES(70,'/ws',4,2,NULL,2000,'in','Friend paid back','','2026-12-06','manual',1798375315);
CREATE TABLE fin_statements (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace     TEXT NOT NULL,
    account_id    INTEGER NOT NULL REFERENCES fin_accounts(id),
    file_name     TEXT NOT NULL,
    file_sha256   TEXT NOT NULL,
    period_start  TEXT NOT NULL CHECK(period_start IS date(period_start)),
    period_end    TEXT NOT NULL CHECK(period_end IS date(period_end)),
    opening_minor INTEGER,
    closing_minor INTEGER,
    status        TEXT NOT NULL CHECK(status IN ('verified','unverified','held','accepted')),
    created_at    INTEGER NOT NULL,
    UNIQUE(workspace, file_sha256)
);
INSERT INTO fin_statements VALUES(1,'/ws',1,'bank-2026-10.csv','a2bb247f78255e277bf7ab72c71be225167975b1965511cb182df5335ca92de3','2026-10-01','2026-10-31',880867,889824,'verified',1798375315);
INSERT INTO fin_statements VALUES(2,'/ws',1,'bank-2026-11.csv','d130eb1611e9e071bcdc0241171aca4e012b6c94f4b4facc48ce2dd027769843','2026-11-01','2026-11-30',889824,911709,'verified',1798375315);
INSERT INTO fin_statements VALUES(3,'/ws',2,'card-2026-10.csv','8e5b613d26636a91afa8d9bdb519ead53181c1ce8fd93ccc0e672dcf8cb1d1bd','2026-10-02','2026-10-31',NULL,NULL,'unverified',1798375315);
INSERT INTO fin_statements VALUES(4,'/ws',3,'savings-november.csv','aab54f7b1ea18b37a717908aa36c3860bb5123d68469bbe1edfc5fc5d3a41e21','2026-11-13','2026-11-14',150000,NULL,'held',1798375315);
CREATE TABLE fin_statement_rows (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    statement_id       INTEGER NOT NULL REFERENCES fin_statements(id) ON DELETE CASCADE,
    position           INTEGER NOT NULL,
    page               INTEGER NOT NULL,
    line               INTEGER NOT NULL,
    raw_json           TEXT, -- NULL: added by the user
    row_date           TEXT NOT NULL CHECK(row_date IS date(row_date)),
    description        TEXT NOT NULL,
    reference          TEXT NOT NULL DEFAULT '',
    category           TEXT NOT NULL DEFAULT '',
    amount_minor       INTEGER NOT NULL CHECK(typeof(amount_minor) = 'integer' AND amount_minor > 0),
    direction          TEXT CHECK(direction IN ('in','out')),
    balance_minor      INTEGER,
    fixed_date         TEXT CHECK(fixed_date IS date(fixed_date)),
    fixed_description  TEXT,
    fixed_amount_minor INTEGER CHECK(fixed_amount_minor > 0),
    fixed_direction    TEXT CHECK(fixed_direction IN ('in','out')),
    ignored            INTEGER NOT NULL DEFAULT 0,
    transaction_id     INTEGER REFERENCES fin_transactions(id) ON DELETE SET NULL
);
INSERT INTO fin_statement_rows VALUES(1,1,0,1,7,'["01 Oct 2026","DIRECT DEBIT MOCKINGTON HOMES RENT","1,450.00","","7,358.67"]','2026-10-01','DIRECT DEBIT MOCKINGTON HOMES RENT','','',145000,'out',735867,NULL,NULL,NULL,NULL,0,2);
INSERT INTO fin_statement_rows VALUES(2,1,1,1,8,'["01 Oct 2026","POS FIZZWOCK CAFE #0003 TESTVILLE","4.81","","7,353.86"]','2026-10-01','POS FIZZWOCK CAFE #0003 TESTVILLE','','',481,'out',735386,NULL,NULL,NULL,NULL,0,3);
INSERT INTO fin_statement_rows VALUES(3,1,2,1,9,'["04 Oct 2026","POS SOCKWOMBLE CLOTHING #0039 TESTVILLE","27.25","","7,326.61"]','2026-10-04','POS SOCKWOMBLE CLOTHING #0039 TESTVILLE','','',2725,'out',732661,NULL,NULL,NULL,NULL,0,4);
INSERT INTO fin_statement_rows VALUES(4,1,3,1,10,'["05 Oct 2026","POS GLUGALOT FUEL #0039 TESTVILLE","36.85","","7,289.76"]','2026-10-05','POS GLUGALOT FUEL #0039 TESTVILLE','','',3685,'out',728976,NULL,NULL,NULL,NULL,0,5);
INSERT INTO fin_statement_rows VALUES(5,1,4,1,11,'["08 Oct 2026","POS NOODLEFROG BISTRO #0023 TESTVILLE","31.45","","7,258.31"]','2026-10-08','POS NOODLEFROG BISTRO #0023 TESTVILLE','','',3145,'out',725831,NULL,NULL,NULL,NULL,0,6);
INSERT INTO fin_statement_rows VALUES(6,1,5,1,12,'["10 Oct 2026","POS ZORBLAT MARKET #0001 TESTVILLE","71.79","","7,186.52"]','2026-10-10','POS ZORBLAT MARKET #0001 TESTVILLE','','',7179,'out',718652,NULL,NULL,NULL,NULL,0,7);
INSERT INTO fin_statement_rows VALUES(7,1,6,1,13,'["10 Oct 2026","POS PICKLEMOOSE DINER #0002 TESTVILLE","24.19","","7,162.33"]','2026-10-10','POS PICKLEMOOSE DINER #0002 TESTVILLE','','',2419,'out',716233,NULL,NULL,NULL,NULL,0,8);
INSERT INTO fin_statement_rows VALUES(8,1,7,1,14,'["11 Oct 2026","POS NOODLEFROG BISTRO #0032 TESTVILLE","22.60","","7,139.73"]','2026-10-11','POS NOODLEFROG BISTRO #0032 TESTVILLE','','',2260,'out',713973,NULL,NULL,NULL,NULL,0,9);
INSERT INTO fin_statement_rows VALUES(9,1,8,1,15,'["12 Oct 2026","DIRECT DEBIT VOLTWICK ENERGY","91.91","","7,047.82"]','2026-10-12','DIRECT DEBIT VOLTWICK ENERGY','','',9191,'out',704782,NULL,NULL,NULL,NULL,0,10);
INSERT INTO fin_statement_rows VALUES(10,1,9,1,16,'["13 Oct 2026","POS QX7 MERCH SVC #0027 TESTVILLE","58.52","","6,989.30"]','2026-10-13','POS QX7 MERCH SVC #0027 TESTVILLE','','',5852,'out',698930,NULL,NULL,NULL,NULL,0,11);
INSERT INTO fin_statement_rows VALUES(11,1,10,1,17,'["15 Oct 2026","DIRECT DEBIT UMBRELLAPHANT INSURANCE","186.00","","6,803.30"]','2026-10-15','DIRECT DEBIT UMBRELLAPHANT INSURANCE','','',18600,'out',680330,NULL,NULL,NULL,NULL,0,12);
INSERT INTO fin_statement_rows VALUES(12,1,11,1,18,'["18 Oct 2026","POS NOODLEFROG BISTRO #0021 TESTVILLE","17.19","","6,786.11"]','2026-10-18','POS NOODLEFROG BISTRO #0021 TESTVILLE','','',1719,'out',678611,NULL,NULL,NULL,NULL,0,13);
INSERT INTO fin_statement_rows VALUES(13,1,12,1,19,'["18 Oct 2026","POS QX7 MERCH SVC #0015 TESTVILLE","43.06","","6,743.05"]','2026-10-18','POS QX7 MERCH SVC #0015 TESTVILLE','','',4306,'out',674305,NULL,NULL,NULL,NULL,0,14);
INSERT INTO fin_statement_rows VALUES(14,1,13,1,20,'["20 Oct 2026","CARD PAYMENT","690.68","","6,052.37"]','2026-10-20','CARD PAYMENT','','',69068,'out',605237,NULL,NULL,NULL,NULL,0,15);
INSERT INTO fin_statement_rows VALUES(15,1,14,1,21,'["25 Oct 2026","ZIBBLE WORKS PAYROLL","","3,350.00","9,402.37"]','2026-10-25','ZIBBLE WORKS PAYROLL','','',335000,'in',940237,NULL,NULL,NULL,NULL,0,16);
INSERT INTO fin_statement_rows VALUES(16,1,15,1,22,'["26 Oct 2026","TRANSFER TO SAVINGS","400.00","","9,002.37"]','2026-10-26','TRANSFER TO SAVINGS','','',40000,'out',900237,NULL,NULL,NULL,NULL,0,17);
INSERT INTO fin_statement_rows VALUES(17,1,16,1,23,'["26 Oct 2026","POS FIZZWOCK CAFE #0029 TESTVILLE","11.23","","8,991.14"]','2026-10-26','POS FIZZWOCK CAFE #0029 TESTVILLE','','',1123,'out',899114,NULL,NULL,NULL,NULL,0,18);
INSERT INTO fin_statement_rows VALUES(18,1,17,1,24,'["28 Oct 2026","POS PRETENDLY FRESH #0017 TESTVILLE","60.77","","8,930.37"]','2026-10-28','POS PRETENDLY FRESH #0017 TESTVILLE','','',6077,'out',893037,NULL,NULL,NULL,NULL,0,19);
INSERT INTO fin_statement_rows VALUES(19,1,18,1,25,'["30 Oct 2026","POS NOODLEFROG BISTRO #0039 TESTVILLE","32.13","","8,898.24"]','2026-10-30','POS NOODLEFROG BISTRO #0039 TESTVILLE','','',3213,'out',889824,NULL,NULL,NULL,NULL,0,20);
INSERT INTO fin_statement_rows VALUES(20,2,0,1,2,'["01.11.2026","DIRECT DEBIT MOCKINGTON HOMES RENT","-1.450,00","7.448,24"]','2026-11-01','DIRECT DEBIT MOCKINGTON HOMES RENT','','',145000,'out',744824,NULL,NULL,NULL,NULL,0,21);
INSERT INTO fin_statement_rows VALUES(21,2,1,1,3,'["01.11.2026","POS GLUGALOT FUEL #0011 TESTVILLE","-32,37","7.415,87"]','2026-11-01','POS GLUGALOT FUEL #0011 TESTVILLE','','',3237,'out',741587,NULL,NULL,NULL,NULL,0,22);
INSERT INTO fin_statement_rows VALUES(22,2,2,1,4,'["02.11.2026","POS NOODLEFROG BISTRO #0039 TESTVILLE","-6,32","7.409,55"]','2026-11-02','POS NOODLEFROG BISTRO #0039 TESTVILLE','','',632,'out',740955,NULL,NULL,NULL,NULL,0,23);
INSERT INTO fin_statement_rows VALUES(23,2,3,1,5,'["03.11.2026","POS ZORBLAT MARKET #0035 TESTVILLE","-49,73","7.359,82"]','2026-11-03','POS ZORBLAT MARKET #0035 TESTVILLE','','',4973,'out',735982,NULL,NULL,NULL,NULL,0,24);
INSERT INTO fin_statement_rows VALUES(24,2,4,1,6,'["07.11.2026","POS ZORBLAT MARKET #0040 TESTVILLE","-45,32","7.314,50"]','2026-11-07','POS ZORBLAT MARKET #0040 TESTVILLE','','',4532,'out',731450,NULL,NULL,NULL,NULL,0,25);
INSERT INTO fin_statement_rows VALUES(25,2,5,1,7,'["08.11.2026","POS SPROCKLE HARDWARE #0014 TESTVILLE","-85,34","7.229,16"]','2026-11-08','POS SPROCKLE HARDWARE #0014 TESTVILLE','','',8534,'out',722916,NULL,NULL,NULL,NULL,0,26);
INSERT INTO fin_statement_rows VALUES(26,2,6,1,8,'["12.11.2026","DIRECT DEBIT VOLTWICK ENERGY","-78,96","7.150,20"]','2026-11-12','DIRECT DEBIT VOLTWICK ENERGY','','',7896,'out',715020,NULL,NULL,NULL,NULL,0,27);
INSERT INTO fin_statement_rows VALUES(27,2,7,1,9,'["13.11.2026","POS ZORBLAT MARKET #0028 TESTVILLE","-55,62","7.094,58"]','2026-11-13','POS ZORBLAT MARKET #0028 TESTVILLE','','',5562,'out',709458,NULL,NULL,NULL,NULL,0,28);
INSERT INTO fin_statement_rows VALUES(28,2,8,1,10,'["14.11.2026","POS TRUNDLEBUS TICKETS #0006 TESTVILLE","-36,34","7.058,24"]','2026-11-14','POS TRUNDLEBUS TICKETS #0006 TESTVILLE','','',3634,'out',705824,NULL,NULL,NULL,NULL,0,29);
INSERT INTO fin_statement_rows VALUES(29,2,9,1,11,'["17.11.2026","POS TRUNDLEBUS TICKETS #0023 TESTVILLE","-6,90","7.051,34"]','2026-11-17','POS TRUNDLEBUS TICKETS #0023 TESTVILLE','','',690,'out',705134,NULL,NULL,NULL,NULL,0,30);
INSERT INTO fin_statement_rows VALUES(30,2,10,1,12,'["17.11.2026","POS GLUGALOT FUEL #0012 TESTVILLE","-7,64","7.043,70"]','2026-11-17','POS GLUGALOT FUEL #0012 TESTVILLE','','',764,'out',704370,NULL,NULL,NULL,NULL,0,31);
INSERT INTO fin_statement_rows VALUES(31,2,11,1,13,'["18.11.2026","POS GLUGALOT FUEL #0024 TESTVILLE","-37,21","7.006,49"]','2026-11-18','POS GLUGALOT FUEL #0024 TESTVILLE','','',3721,'out',700649,NULL,NULL,NULL,NULL,0,32);
INSERT INTO fin_statement_rows VALUES(32,2,12,1,14,'["20.11.2026","CARD PAYMENT","-571,81","6.434,68"]','2026-11-20','CARD PAYMENT','','',57181,'out',643468,NULL,NULL,NULL,NULL,0,33);
INSERT INTO fin_statement_rows VALUES(33,2,13,1,15,'["22.11.2026","POS PRETENDLY FRESH #0009 TESTVILLE","-75,68","6.359,00"]','2026-11-22','POS PRETENDLY FRESH #0009 TESTVILLE','','',7568,'out',635900,NULL,NULL,NULL,NULL,0,34);
INSERT INTO fin_statement_rows VALUES(34,2,14,1,16,'["22.11.2026","POS TRUNDLEBUS TICKETS #0029 TESTVILLE","-29,18","6.329,82"]','2026-11-22','POS TRUNDLEBUS TICKETS #0029 TESTVILLE','','',2918,'out',632982,NULL,NULL,NULL,NULL,0,35);
INSERT INTO fin_statement_rows VALUES(35,2,15,1,17,'["24.11.2026","POS ZORBLAT MARKET #0032 TESTVILLE","-83,32","6.246,50"]','2026-11-24','POS ZORBLAT MARKET #0032 TESTVILLE','','',8332,'out',624650,NULL,NULL,NULL,NULL,0,36);
INSERT INTO fin_statement_rows VALUES(36,2,16,1,18,'["25.11.2026","ZIBBLE WORKS PAYROLL","3.350,00","9.596,50"]','2026-11-25','ZIBBLE WORKS PAYROLL','','',335000,'in',959650,NULL,NULL,NULL,NULL,0,37);
INSERT INTO fin_statement_rows VALUES(37,2,17,1,19,'["26.11.2026","TRANSFER TO SAVINGS","-400,00","9.196,50"]','2026-11-26','TRANSFER TO SAVINGS','','',40000,'out',919650,NULL,NULL,NULL,NULL,0,38);
INSERT INTO fin_statement_rows VALUES(38,2,18,1,20,'["26.11.2026","POS PICKLEMOOSE DINER #0007 TESTVILLE","-6,67","9.189,83"]','2026-11-26','POS PICKLEMOOSE DINER #0007 TESTVILLE','','',667,'out',918983,NULL,NULL,NULL,NULL,0,39);
INSERT INTO fin_statement_rows VALUES(39,2,19,1,21,'["28.11.2026","POS PRETENDLY FRESH #0026 TESTVILLE","-42,24","9.147,59"]','2026-11-28','POS PRETENDLY FRESH #0026 TESTVILLE','','',4224,'out',914759,NULL,NULL,NULL,NULL,0,40);
INSERT INTO fin_statement_rows VALUES(40,2,20,1,22,'["30.11.2026","POS ZORBLAT MARKET #0035 TESTVILLE","-14,64","9.132,95"]','2026-11-30','POS ZORBLAT MARKET #0035 TESTVILLE','','',1464,'out',913295,NULL,NULL,NULL,NULL,0,41);
INSERT INTO fin_statement_rows VALUES(41,2,21,1,23,'["30.11.2026","POS GLUGALOT FUEL #0015 TESTVILLE","-15,86","9.117,09"]','2026-11-30','POS GLUGALOT FUEL #0015 TESTVILLE','','',1586,'out',911709,NULL,NULL,NULL,NULL,0,42);
INSERT INTO fin_statement_rows VALUES(42,3,0,1,2,'["2026-10-02","QUIMBLE GROCER TESTVILLE","14.20"]','2026-10-02','QUIMBLE GROCER TESTVILLE','','',1420,'out',NULL,NULL,NULL,NULL,NULL,0,43);
INSERT INTO fin_statement_rows VALUES(43,3,1,1,3,'["2026-10-03","TRUNDLEBUS TICKETS TESTVILLE","10.52"]','2026-10-03','TRUNDLEBUS TICKETS TESTVILLE','','',1052,'out',NULL,NULL,NULL,NULL,NULL,0,44);
INSERT INTO fin_statement_rows VALUES(44,3,2,1,4,'["2026-10-05","ZORBLAT MARKET TESTVILLE","13.65"]','2026-10-05','ZORBLAT MARKET TESTVILLE','','',1365,'out',NULL,NULL,NULL,NULL,NULL,0,45);
INSERT INTO fin_statement_rows VALUES(45,3,3,1,5,'["2026-10-05","WAFFLEGNOME BAKERY TESTVILLE","24.17"]','2026-10-05','WAFFLEGNOME BAKERY TESTVILLE','','',2417,'out',NULL,NULL,NULL,NULL,NULL,0,46);
INSERT INTO fin_statement_rows VALUES(46,3,4,1,6,'["2026-10-05","TRUNDLEBUS TICKETS TESTVILLE","18.42"]','2026-10-05','TRUNDLEBUS TICKETS TESTVILLE','','',1842,'out',NULL,NULL,NULL,NULL,NULL,0,47);
INSERT INTO fin_statement_rows VALUES(47,3,5,1,7,'["2026-10-06","FIZZWOCK CAFE TESTVILLE","10.26"]','2026-10-06','FIZZWOCK CAFE TESTVILLE','','',1026,'out',NULL,NULL,NULL,NULL,NULL,0,48);
INSERT INTO fin_statement_rows VALUES(48,3,6,1,8,'["2026-10-08","PLONKVID *4133","15.49"]','2026-10-08','PLONKVID *4133','','',1549,'out',NULL,NULL,NULL,NULL,NULL,0,49);
INSERT INTO fin_statement_rows VALUES(49,3,7,1,9,'["2026-10-08","QUIMBLE GROCER TESTVILLE","26.02"]','2026-10-08','QUIMBLE GROCER TESTVILLE','','',2602,'out',NULL,NULL,NULL,NULL,NULL,0,50);
INSERT INTO fin_statement_rows VALUES(50,3,8,1,10,'["2026-10-10","GLUGALOT FUEL TESTVILLE","12.11"]','2026-10-10','GLUGALOT FUEL TESTVILLE','','',1211,'out',NULL,NULL,NULL,NULL,NULL,0,51);
INSERT INTO fin_statement_rows VALUES(51,3,9,1,11,'["2026-10-14","PICKLEMOOSE DINER TESTVILLE","36.90"]','2026-10-14','PICKLEMOOSE DINER TESTVILLE','','',3690,'out',NULL,NULL,NULL,NULL,NULL,0,52);
INSERT INTO fin_statement_rows VALUES(52,3,10,1,12,'["2026-10-16","GLUGALOT FUEL TESTVILLE","36.37"]','2026-10-16','GLUGALOT FUEL TESTVILLE','','',3637,'out',NULL,NULL,NULL,NULL,NULL,0,53);
INSERT INTO fin_statement_rows VALUES(53,3,11,1,13,'["2026-10-17","WUMBLESONG MUSIC","9.99"]','2026-10-17','WUMBLESONG MUSIC','','',999,'out',NULL,NULL,NULL,NULL,NULL,0,54);
INSERT INTO fin_statement_rows VALUES(54,3,12,1,14,'["2026-10-18","BUMBLEPAGE BOOKS TESTVILLE","77.41"]','2026-10-18','BUMBLEPAGE BOOKS TESTVILLE','','',7741,'out',NULL,NULL,NULL,NULL,NULL,0,55);
INSERT INTO fin_statement_rows VALUES(55,3,13,1,15,'["2026-10-20","PRETENDLY FRESH TESTVILLE","45.10"]','2026-10-20','PRETENDLY FRESH TESTVILLE','','',4510,'out',NULL,NULL,NULL,NULL,NULL,0,56);
INSERT INTO fin_statement_rows VALUES(56,3,14,1,16,'["2026-10-21","PAYMENT RECEIVED THANK YOU","-690.68"]','2026-10-21','PAYMENT RECEIVED THANK YOU','','',69068,'in',NULL,NULL,NULL,NULL,NULL,0,57);
INSERT INTO fin_statement_rows VALUES(57,3,15,1,17,'["2026-10-21","SPROCKLE HARDWARE TESTVILLE","48.06"]','2026-10-21','SPROCKLE HARDWARE TESTVILLE','','',4806,'out',NULL,NULL,NULL,NULL,NULL,0,58);
INSERT INTO fin_statement_rows VALUES(58,3,16,1,18,'["2026-10-23","PRETENDLY FRESH TESTVILLE","20.97"]','2026-10-23','PRETENDLY FRESH TESTVILLE','','',2097,'out',NULL,NULL,NULL,NULL,NULL,0,59);
INSERT INTO fin_statement_rows VALUES(59,3,17,1,19,'["2026-10-27","PRETENDLY FRESH TESTVILLE","64.75"]','2026-10-27','PRETENDLY FRESH TESTVILLE','','',6475,'out',NULL,NULL,NULL,NULL,NULL,0,60);
INSERT INTO fin_statement_rows VALUES(60,3,18,1,20,'["2026-10-27","NOODLEFROG BISTRO TESTVILLE","36.42"]','2026-10-27','NOODLEFROG BISTRO TESTVILLE','','',3642,'out',NULL,NULL,NULL,NULL,NULL,0,61);
INSERT INTO fin_statement_rows VALUES(61,3,19,1,21,'["2026-10-27","BUMBLEPAGE BOOKS TESTVILLE","18.17"]','2026-10-27','BUMBLEPAGE BOOKS TESTVILLE','','',1817,'out',NULL,NULL,NULL,NULL,NULL,0,62);
INSERT INTO fin_statement_rows VALUES(62,3,20,1,22,'["2026-10-29","QUIMBLE GROCER TESTVILLE","46.56"]','2026-10-29','QUIMBLE GROCER TESTVILLE','','',4656,'out',NULL,NULL,NULL,NULL,NULL,0,63);
INSERT INTO fin_statement_rows VALUES(63,3,21,1,23,'["2026-10-30","PICKLEMOOSE DINER TESTVILLE","24.97"]','2026-10-30','PICKLEMOOSE DINER TESTVILLE','','',2497,'out',NULL,NULL,NULL,NULL,NULL,0,64);
INSERT INTO fin_statement_rows VALUES(64,3,22,1,24,'["2026-10-31","REFUND BUMBLEPAGE BOOKS TESTVILLE","-38.70"]','2026-10-31','REFUND BUMBLEPAGE BOOKS TESTVILLE','','',3870,'in',NULL,NULL,NULL,NULL,NULL,0,65);
INSERT INTO fin_statement_rows VALUES(65,4,0,1,3,'["13/11/2026","Interest","","4.50","1504.50"]','2026-11-13','Interest','','',450,'in',150450,NULL,NULL,NULL,NULL,0,NULL);
INSERT INTO fin_statement_rows VALUES(66,4,1,1,4,'["14/11/2026","Fee","4.00","","1500.00"]','2026-11-14','Fee','','',400,'out',150000,NULL,NULL,NULL,NULL,0,NULL);
CREATE TABLE fin_layouts (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id   INTEGER NOT NULL REFERENCES fin_accounts(id) ON DELETE CASCADE,
    fingerprint  TEXT NOT NULL,
    choices_json TEXT NOT NULL,
    UNIQUE(account_id, fingerprint)
);
INSERT INTO fin_layouts VALUES(1,1,'table|date|description|debit|credit|balance','{"columns":{"balance":4,"credit":3,"date":0,"debit":2,"description":1},"day_first":null,"decimal":".","unsigned_is":null}');
INSERT INTO fin_layouts VALUES(2,1,'table|date|description|amount|balance','{"columns":{"amount":2,"balance":3,"date":0,"description":1},"day_first":true,"decimal":",","unsigned_is":"in"}');
INSERT INTO fin_layouts VALUES(3,2,'table|date|description|amount','{"columns":{"amount":2,"date":0,"description":1},"day_first":null,"decimal":".","unsigned_is":"out"}');
CREATE TABLE fin_matches (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace TEXT NOT NULL,
    kind      TEXT NOT NULL CHECK(kind IN ('same','transfer')),
    status    TEXT NOT NULL CHECK(status IN ('suggested','rejected')),
    first_id  INTEGER NOT NULL REFERENCES fin_transactions(id) ON DELETE CASCADE,
    second_id INTEGER NOT NULL REFERENCES fin_transactions(id) ON DELETE CASCADE,
    reason    TEXT NOT NULL,
    UNIQUE(kind, first_id, second_id)
);
INSERT INTO fin_matches VALUES(1,'/ws','same','suggested',1,25,'near');
INSERT INTO fin_matches VALUES(2,'/ws','transfer','suggested',15,57,'transfer');
CREATE TABLE fin_rates (
    workspace     TEXT NOT NULL,
    from_currency TEXT NOT NULL,
    to_currency   TEXT NOT NULL,
    rate_e8       INTEGER NOT NULL CHECK(rate_e8 > 0),
    rate_date     TEXT NOT NULL,
    PRIMARY KEY(workspace, from_currency, to_currency)
);
INSERT INTO fin_rates VALUES('/ws','EUR','USD',110000000,'2026-12-27');
CREATE TABLE fin_operations (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace  TEXT NOT NULL,
    label      TEXT NOT NULL,
    made_by    TEXT NOT NULL CHECK(made_by IN ('user','ai')),
    created_at INTEGER NOT NULL
);
INSERT INTO fin_operations VALUES(1,'/ws','Changed the profile','user',1798375315);
INSERT INTO fin_operations VALUES(2,'/ws','Saved the account Everyday Account','user',1798375315);
INSERT INTO fin_operations VALUES(3,'/ws','Saved the account Credit Card','user',1798375315);
INSERT INTO fin_operations VALUES(4,'/ws','Saved the account Savings Account','user',1798375315);
INSERT INTO fin_operations VALUES(5,'/ws','Saved the account Wallet','user',1798375315);
INSERT INTO fin_operations VALUES(6,'/ws','Saved the account Euro account','user',1798375315);
INSERT INTO fin_operations VALUES(7,'/ws','Added a rule for zorblat','user',1798375315);
INSERT INTO fin_operations VALUES(8,'/ws','Added a rule for zorblat','user',1798375315);
INSERT INTO fin_operations VALUES(9,'/ws','Added a rule for quimble','user',1798375315);
INSERT INTO fin_operations VALUES(10,'/ws','Added a rule for fizzwock','user',1798375315);
INSERT INTO fin_operations VALUES(11,'/ws','Added a rule for mockington','user',1798375315);
INSERT INTO fin_operations VALUES(12,'/ws','Added a rule for payroll','user',1798375315);
INSERT INTO fin_operations VALUES(13,'/ws','Added Zorblat 45.32','user',1798375315);
INSERT INTO fin_operations VALUES(14,'/ws','Imported bank-2026-10.csv','user',1798375315);
INSERT INTO fin_operations VALUES(15,'/ws','Imported bank-2026-11.csv','user',1798375315);
INSERT INTO fin_operations VALUES(16,'/ws','Imported card-2026-10.csv','user',1798375315);
INSERT INTO fin_operations VALUES(17,'/ws','Imported savings-november.csv','user',1798375315);
INSERT INTO fin_operations VALUES(18,'/ws','Added a transfer to Wallet','user',1798375315);
INSERT INTO fin_operations VALUES(19,'/ws','Added Corner kiosk 6.5','user',1798375315);
INSERT INTO fin_operations VALUES(20,'/ws','Added Interest 12','user',1798375315);
INSERT INTO fin_operations VALUES(21,'/ws','Added Friend paid back 20','user',1798375315);
INSERT INTO fin_operations VALUES(22,'/ws','Changed budgets','user',1798375315);
INSERT INTO fin_operations VALUES(23,'/ws','Changed goals','user',1798375315);
INSERT INTO fin_operations VALUES(24,'/ws','Changed the rate of EUR','user',1798375315);
INSERT INTO fin_operations VALUES(26,'/ws','Set the category other on 1 transactions','user',1798375316);
CREATE TABLE fin_changes (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    operation_id INTEGER NOT NULL REFERENCES fin_operations(id) ON DELETE CASCADE,
    table_name   TEXT NOT NULL,
    row_id       INTEGER NOT NULL,
    before_json  TEXT, -- NULL: the row was added
    after_json   TEXT  -- NULL: the row was deleted
);
INSERT INTO fin_changes VALUES(1,1,'fin_categories',9,NULL,'{"id":9,"workspace":"/ws","parent_id":null,"name":"shopping","type":"expense"}');
INSERT INTO fin_changes VALUES(2,1,'fin_categories',10,NULL,'{"id":10,"workspace":"/ws","parent_id":null,"name":"insurance","type":"expense"}');
INSERT INTO fin_changes VALUES(3,1,'fin_profile',1,NULL,'{"workspace":"/ws","currency":"USD","monthly_income_minor":335000}');
INSERT INTO fin_changes VALUES(4,2,'fin_accounts',1,NULL,'{"id":1,"workspace":"/ws","name":"Everyday Account","type":"checking","currency":"USD","opening_minor":0,"opening_date":null}');
INSERT INTO fin_changes VALUES(5,3,'fin_accounts',2,NULL,'{"id":2,"workspace":"/ws","name":"Credit Card","type":"credit","currency":"USD","opening_minor":-41235,"opening_date":null}');
INSERT INTO fin_changes VALUES(6,4,'fin_accounts',3,NULL,'{"id":3,"workspace":"/ws","name":"Savings Account","type":"savings","currency":"USD","opening_minor":150000,"opening_date":null}');
INSERT INTO fin_changes VALUES(7,5,'fin_accounts',4,NULL,'{"id":4,"workspace":"/ws","name":"Wallet","type":"cash","currency":"USD","opening_minor":0,"opening_date":null}');
INSERT INTO fin_changes VALUES(8,6,'fin_accounts',5,NULL,'{"id":5,"workspace":"/ws","name":"Euro account","type":"checking","currency":"EUR","opening_minor":25000,"opening_date":null}');
INSERT INTO fin_changes VALUES(9,7,'fin_category_rules',1,NULL,'{"id":1,"workspace":"/ws","merchant_contains":"zorblat","category_id":1}');
INSERT INTO fin_changes VALUES(10,8,'fin_category_rules',2,NULL,'{"id":2,"workspace":"/ws","merchant_contains":"zorblat","category_id":9}');
INSERT INTO fin_changes VALUES(11,9,'fin_category_rules',3,NULL,'{"id":3,"workspace":"/ws","merchant_contains":"quimble","category_id":1}');
INSERT INTO fin_changes VALUES(12,10,'fin_category_rules',4,NULL,'{"id":4,"workspace":"/ws","merchant_contains":"fizzwock","category_id":2}');
INSERT INTO fin_changes VALUES(13,11,'fin_category_rules',5,NULL,'{"id":5,"workspace":"/ws","merchant_contains":"mockington","category_id":5}');
INSERT INTO fin_changes VALUES(14,12,'fin_category_rules',6,NULL,'{"id":6,"workspace":"/ws","merchant_contains":"payroll","category_id":8}');
CREATE TABLE fin_budgets (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace    TEXT NOT NULL,
    category_id  INTEGER NOT NULL REFERENCES fin_categories(id),
    currency     TEXT NOT NULL,
    amount_minor INTEGER NOT NULL CHECK(amount_minor > 0),
    UNIQUE(workspace, category_id, currency)
);
INSERT INTO fin_budgets VALUES(1,'/ws',1,'USD',45000);
INSERT INTO fin_budgets VALUES(2,'/ws',2,'USD',25000);
CREATE TABLE fin_goals (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace    TEXT NOT NULL,
    name         TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK(kind IN ('savings','debt')),
    account_id   INTEGER REFERENCES fin_accounts(id),
    currency     TEXT NOT NULL,
    target_minor INTEGER NOT NULL,
    target_date  TEXT
);
INSERT INTO fin_goals VALUES(1,'/ws','Rainy day','savings',3,'USD',1500000,'2027-12-31');
INSERT INTO fin_goals VALUES(2,'/ws','New bike','savings',3,'USD',90000,NULL);
INSERT INTO fin_goals VALUES(3,'/ws','Someday','savings',NULL,'USD',10000,NULL);
CREATE TABLE fin_category_rules (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace         TEXT NOT NULL,
    merchant_contains TEXT NOT NULL,
    category_id       INTEGER NOT NULL REFERENCES fin_categories(id)
);
INSERT INTO fin_category_rules VALUES(1,'/ws','zorblat',1);
INSERT INTO fin_category_rules VALUES(2,'/ws','zorblat',9);
INSERT INTO fin_category_rules VALUES(3,'/ws','quimble',1);
INSERT INTO fin_category_rules VALUES(4,'/ws','fizzwock',2);
INSERT INTO fin_category_rules VALUES(5,'/ws','mockington',5);
INSERT INTO fin_category_rules VALUES(6,'/ws','payroll',8);
CREATE TABLE fin_profile (
    workspace            TEXT PRIMARY KEY,
    currency             TEXT NOT NULL,
    monthly_income_minor INTEGER
);
INSERT INTO fin_profile VALUES('/ws','USD',335000);
CREATE TABLE ds_a143adeb_finance_widgets (
                    id          INTEGER PRIMARY KEY AUTOINCREMENT,
                    data        TEXT NOT NULL,
                    created_at  INTEGER NOT NULL);
INSERT INTO ds_a143adeb_finance_widgets VALUES(1,'{"saved_at":1798375316,"widgets":[{"kind":"kpi","source":"net_worth","title":"Net worth"}]}',1798375316);
INSERT INTO data_stores VALUES('/ws','finance_widgets','ds_a143adeb_finance_widgets',1798375316);
CREATE INDEX idx_fin_txn_ws_date  ON fin_transactions(workspace, transaction_date);
CREATE INDEX idx_fin_txn_account  ON fin_transactions(account_id);
CREATE INDEX idx_fin_txn_category ON fin_transactions(category_id);
CREATE UNIQUE INDEX idx_fin_txn_transfer
    ON fin_transactions(transfer_id, direction) WHERE transfer_id IS NOT NULL;
CREATE INDEX idx_fin_stmt_account ON fin_statements(account_id);
CREATE INDEX idx_fin_row_statement   ON fin_statement_rows(statement_id, position);
CREATE INDEX idx_fin_row_transaction ON fin_statement_rows(transaction_id);
CREATE INDEX idx_fin_match_first  ON fin_matches(first_id);
CREATE INDEX idx_fin_match_second ON fin_matches(second_id);
CREATE INDEX idx_fin_change_operation ON fin_changes(operation_id);
