# Cost scenarios, not invoices

Source: [Cloudflare R2 pricing](https://developers.cloudflare.com/r2/pricing/), reviewed 2026-12-12. Verify current rates and your subscription before using the dashboard. Prices in USD:

| Item | Standard | Infrequent Access | Monthly Standard allowance per account |
|---|---:|---:|---:|
| GB-month | 0.015 or 0.0185 | 0.01 | 10 |
| Million Class A requests | 4.50 | 9.00 | 1 million requests |
| Million Class B requests | 0.36 | 0.90 | 10 million requests |
| GB retrieved | — | 0.01 | — |

Cloudflare announced the higher Standard rate for new/re-subscribing pay-as-you-go users from Jan 1, 2027, existing subscriptions from Mar 15, 2027, and contract rates until renewal. Set **Standard $/GB-month** accordingly. Direct R2 egress is free; other services, reserved capacity, bucket-count charges and contract terms are outside these panels.

## What the dashboard calculates

All scenarios operate on **one job and instance**, before Grafana bucket and class filters. Use one unfiltered exporter for the entire account. Never add multiple replicas or give each bucket its own free tier.

* Storage: hold today's last payload observations constant for a hypothetical 30 days. Sum per recognizable class, divide by 1,000,000,000 (decimal GB assumption), round **up once** and subtract 10 units only for Standard, flooring at zero. Apply the class price. The allowance ratio uses unrounded size. For example, two Standard buckets at 6 and 4.1 GB give 11 units less 10, not two free buckets. Only class labels matching Standard or Infrequent Access (case insensitive, optional separator) participate. No recognized class means no estimate. Metadata and unseen buckets aren't imputed.
* Requests: for each of A and B take observed **successful** counter increases over 24h by reported `storage_class`, multiply by 30 and round up to whole millions per class. For `Standard`, subtract the matching account allowance, flooring at zero. Apply the corresponding request price. `InfrequentAccess` gets its own price and no allowance. Unrecognized or unavailable classes are excluded rather than silently priced as Standard. Ratios compare projected Standard requests to the allowance. We require prior history, a successful cycle, no observed failures over 24h and no observed skipped windows or collection counter resets. These checks cannot prove completeness. A scrape gap, deployment, delayed ingestion, expired series or missing initial counter increment can change the result. A new exporter may show no estimate for a day or longer.

## Why there is no invoice total or month-to-date graph

Billing uses average daily **peak** storage over a billing period (Cloudflare illustrates 30 days), not last value or a simple average of Prometheus samples. Analytics may miss peaks. IA has a 30-day minimum even after deletion, replacement or transition; retrieval includes reads and copies. There are no object histories or reliable class-attributed retrieval bytes in these aggregates. Download estimates exclude small transfers and cannot be substituted. IA has no Standard allowance.

An operation type is not a billing verdict. Authentication/authorization failures are not charged, but e.g. PutObject 412 or BadDigest 400 may be billed. The reported request storage class is an analytics dimension, not an invoice line. Unknown actions and billing adjustments cannot be resolved from these dimensions. Class A is not synonymous with writes (it includes listing). The exporter never requests keys or contents to fill these gaps.

A rolling 30 days isn't the calendar month, and no restart-proof history, account billing boundary, complete daily peaks or exact billable operation ledger is available here. For actual month-to-date usage, contract pricing or forecasting a specific bill, reconcile against Cloudflare billing, not these scenarios. Review and update dashboard formulas and fixtures when pricing changes.
