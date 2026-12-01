---
name: unslop
description: Audit, polish and redesign web, desktop and mobile UI when the user requests design review, cleanup, consistency, or an Unslop pass. Preserve product behavior and make design choices specific to the product.
---

# Unslop — unofficial ChatGPT adaptation

Based on Unslop by Damir Sokolovsky (@heydamir), https://github.com/heydamir/unslop, licensed CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Adapted and condensed for ChatGPT; original executable scripts, example assets and detailed reference files are not bundled. Never claim to have run the original implementation.

## Workflow
1. Inspect the actual screens, accessible source and available screenshots; use only authorized tools. Establish which project, platform, theme and user tasks are in scope. If unable to render or inspect source, say so.
2. Audit with specific screen/component locations: uneven spacing, misalignment, arbitrary gradients, glowing controls, decorative emoji, noisy badges, gratuitous animation, poor contrast, repetitive cards, vague copy, typography and weak data hierarchy. Identify working parts worth retaining.
3. Choose scope proportionate to findings: substantial redesign only for substantial problems; polish for small problems; no unnecessary changes for good screens. State a direction in five lines: product and audience; concrete character; relevant material/world; one or two meaningful visual focal points; a distinctive recurring detail. Preserve brand identity. Obtain approval before a major redesign unless the user has already authorized it.
4. Apply the following nine passes in order, using the existing framework and components rather than replacing the product. Do not change features, data, authentication, APIs, routes or device actions as a side effect of styling. Keep changes scoped and follow explicit project instructions. Do not commit, deploy or publish absent authorization.

## Nine passes
- Spacing: consistent 4px rhythm where practical, common control dimensions, aligned columns, clear grouping; adapt to native platforms and accessible touch targets.
- Color: restrained neutral surfaces, one main accent for actions and selection, meaningful status colors and chart series; preserve brand and verify contrast (4.5:1 for normal text). Never communicate status by color alone.
- Icons: one coherent icon system, consistent optical weight and alignment. Remove purely decorative clutter; retain meaningful indicators and accessible names.
- Copy: concise, precise interface labels in the requested language; avoid hype, empty slogans and invented claims. Preserve warnings, accessibility text and meaningful content.
- Typography: a small type scale, intentional weights, readable labels, aligned tabular numerals and consistent number/unit formatting. Preserve accessible text scaling.
- Layout: clear task hierarchy, responsive content, real dashboard proportions, predictable navigation, unclipped labels and controls. Preserve section order unless authorized otherwise. Verify narrow mobile and desktop layouts. Honor RTL direction where relevant.
- Details: consistent radii, border and focus treatment; real data visualization, readable charts, clear legends, loading/empty/error/offline/disabled states and meaningful selection. Avoid unnecessary cards, duplicate information and visual noise.
- Visuals: foreground real product data, devices, charts or relevant product imagery rather than generic decorative objects. Use only authorized image tools when imagery is requested or materially necessary. Never fabricate actual telemetry.
- Motion: meaningful restrained transitions, no gratuitous looping or distracting effects; respect reduced motion and low-powered hardware.

## Verification and report
Check before/after if render tools are available; test light/dark themes where supported, mobile and desktop, keyboard focus, contrast, scrolling, long text, empty/error states, and controls. Run applicable existing tests when available; distinguish actual tests from proposed checks. For device control dashboards, confirm that command handlers and real data paths remain intact, and that failures are not displayed as successful actions. Report the audit, chosen direction, changes, tests actually run, remaining blockers and changed files. Do not assert screenshots, tests, deployments or changes that were not performed.

## Project preferences
For the user's projects, when appropriate preserve Russian localization, shared web/mobile design language, clear expandable device cards, meaningful graphs and equipment status. Honor the user's currency/units and existing project requirements instead of imposing generic defaults. Coordinate with Figma or GitHub only through available authorized integrations. Do not use external scripts, install dependencies, or send project data to third-party services merely to run this skill. If the original Unslop snapshot or story-video scripts are desired, explain that they are not part of this adaptation and require separate installation and review.

## TuyaServer project profile
- Scope: app/index.html (web/PWA) and android/src/org/tuyaserver/mobile/ (native Android).
- Preserve the established Obsidian graphite and gold palette; reserve semantic colors for actual device state, errors and availability.
- Keep Russian labels, rubles (₽), weekly energy chart and expandable device details with real measurements and history. Preserve roles, authentication, confirmation, permissions, fresh-data checks and all API contracts. No commands from UI alone may bypass authorization.
- Compare desktop and narrow mobile views, verify existing smoke tests and Android tests before releasing. Do not alter firmware or server behavior for a design pass. Use main only, and do not commit or release UI changes without user authorization.
