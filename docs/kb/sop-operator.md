---
status: active
audience: operator
title: Operator refund SOP
---

# Operator refund SOP

This procedure is operator-only. It must not appear in customer search results
and must not be reproduced in a customer-facing answer.

## Scope

Use this SOP when a customer reports a failed, duplicate, cancelled, or disputed
order and the deployment exposes a permitted refund or compensation workflow.
The exact tools and actions depend on the enabled Modules and the operator's
permissions.

## Preconditions

- The operator can identify the signed-in customer or has verified the support
  contact through the approved support process.
- The order identifier belongs to that customer or the operator has a documented
  department/all-data scope.
- The payment and order status are current.
- The operator has permission for the proposed action.
- A destructive action has an approval route when the Capability descriptor
  requires one.

## Procedure

1. Verify the order id, amount, currency, payment state, and customer identity.
2. Check for an existing refund or compensation to avoid duplicate execution.
3. Preview the proposed action and review the target, amount, and reason.
4. Use the approved product action or assistant confirmation flow.
5. If approval is required, wait for the recorded approval; do not execute the
   underlying action directly.
6. Confirm the result from the authoritative order/payment state, not only from a
   success toast.
7. Record the reason, approval reference, result, and customer communication in
   the approved case or audit context.

## Stop conditions

Stop and escalate when:

- the customer and order do not match
- the amount differs from the verified request
- a duplicate refund may already exist
- the payment state is ambiguous or provider callbacks are delayed
- the required approval cannot be obtained
- the action is denied by policy
- the available tool does not support the requested currency or method

A denied request must not be retried through another tool or direct database
change.

## Account access requests

For account, session, or identity issues:

1. Verify the requester through the support process.
2. Inspect security and session status without requesting the customer's
   password or one-time code.
3. Revoke or change only the state required to resolve the issue.
4. Record the reason and result.
5. Avoid sharing opaque session identifiers with the customer.

## Messaging and campaign issues

For delayed delivery:

- inspect campaign and job status before retrying
- check whether the recipient is eligible for the channel
- avoid creating duplicate sends
- use delivery evidence rather than assuming queue acceptance means delivery

## Using the operator assistant

The assistant may search operator documentation and propose permitted tools.
Before confirming a mutating action:

- verify the acting operator and permission scope
- compare the proposed arguments with the source system
- review approval and idempotency requirements
- reject unclear or out-of-scope actions

An assistant cannot approve its own operation or override a failed authorization
check.

## Evidence and closure

Close the case with:

- order or affected record id
- requested outcome
- action and approval reference
- authoritative before/after state
- audit or case reference
- customer-facing resolution
- remaining provider-side delay or follow-up

Never store passwords, one-time codes, full payment credentials, or provider API
keys in the case notes.
