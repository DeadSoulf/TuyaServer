# Android UI style rules

- All new and modified screens must use the currently approved visual language, including rounded corners, spacing, colors, typography, interactive states, and accessibility.
- Shared components and design tokens are the source of truth; do not introduce unstyled system dialogs or buttons.
- When a new design is approved, update the shared tokens/components and migrate existing screens consistently. Exceptions require explicit approval.
- Before APK release, review the camera wall, property popup, energy chart, tariff settings, and navigation visually on a device or emulator. A passing compiler alone is insufficient.
- Preserve stored plan IDs, sensor/camera positions, and server-backed settings while updating visual components.
