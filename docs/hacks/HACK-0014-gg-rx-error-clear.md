<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0014 — Consuming GG RX data clears framing error

- Registered for the linked GG UART in ADR-0015 cut 2, default on.
- Applies to any linked seat that consumes $04 with $05.D2 set after a bad stop bit.
- With the hypothesis enabled, clear that seat's framing-error flag on the consuming read. With it disabled, retain the error until receive completion or reset. A debugger peek preserves all flags. Request release and ready handling are independent.
- The core reports activation with its seat through the observer and includes the setting in pair state. Strict execution stops before the affected read commits. Runtime, UI, MCP, replay and netplay consume the setting and diagnostic when the pair session is wired.
- Sega documents request release. Clearing framing error on the same read has unknown hardware confidence. Inject a bad stop, observe $05 before and after consuming $04 with no intervening reception, and repeat near a receive completion on identified boards. [System §5.3](../specs/sms/system.md#53-linked-gg), measurement prior discussion.
