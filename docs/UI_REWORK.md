
## 8. References and icon policy

Patterns borrowed from UI-Skills (`ibelick/ui-skills`) and the AI-agent UI gallery on
collectui.com: a persistent left rail instead of tabs, one content surface with a single
primary action per view, a command palette for power users, empty states that teach the next
step, status pills/dots rather than banners, and quiet editorial typography with restrained
surfaces.

**Path of Exile iconography.** Game art is GGG-copyrighted, so nothing is bundled:

* **Bundled (procedural):** `crate::poe_icons` paints currency orbs with the in-game colour
  families (chaos silver-blue, exalted gold, divine pale gold, regal blue, alchemy amber,
  transmutation teal, vaal crimson) as filled discs + rim + specular arc + centre glyph. Used
  next to every price via `price_with_orb`, and in the method picker for currency costs.
* **Local atlas (optional):** `poe_icons::AtlasSource` accepts a directory of art the user
  already owns (e.g. their PoE install's `Art/2DItems/Currency`). When present the real art
  may be drawn; when absent the procedural set is used. The repository never ships, mirrors
  or downloads GGG assets.
