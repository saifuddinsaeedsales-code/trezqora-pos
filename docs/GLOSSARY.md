# TREZQORA glossary

Terms as shown to users. Stored keys keep their original spelling (see the last section).

| Term | Meaning |
| --- | --- |
| **Customer Credit** | The amount owed by the customer to the pharmacy: goods taken on credit (the `CREDIT` payment leg of an invoice), less the customer's later payments (`CRV` receipts) and returns reversed to it (`CREDIT_ADJUST`). A negative balance means the pharmacy owes the customer (for example after a return on a credit invoice that was already paid). |
| **Credit Account** | The customer's running record of Customer Credit: the party ledger entries for that customer and their balance. |
| **Credit** | Short label for Customer Credit on compact pills and payment buttons. |
| **Customer Credit recovery (CRV)** | A receipt of money from a customer against their Credit Account (`TF01-A02`). |

## Stored names that do not change

The permission key `tf_khata_recovery`, database tables and columns, enum values, IPC command and field names, LAN
sync payload fields, and text already stored in hash-chained rows keep their original spelling. Older text that
uses the retired word is mapped to "Customer Credit" when shown (`src/lib/terms.ts`), and the stored rows still
verify unchanged.
