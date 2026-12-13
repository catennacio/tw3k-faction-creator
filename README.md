<p align="center">
  <img src="src/data/tw3k-faction-creator.png" alt="TW3K Faction Creator icon: a jade TW3K war banner, a calligraphy brush and a smiling strategist" width="128">
</p>

<h1 align="center">TW3K Faction Creator</h1>

<p align="center"><strong>Design your own faction, founder and court for Total War: THREE KINGDOMS, then play it in a new 190 CE campaign.</strong></p>

<p align="center">
  Windows &amp; macOS &nbsp;·&nbsp; Romance and Records &nbsp;·&nbsp; Vanilla, TROM 5.2 and 190 Expanded
</p>

<p align="center">
  <a href="#download"><strong>Download</strong></a> &nbsp;·&nbsp;
  <a href="#quick-start">Quick start</a> &nbsp;·&nbsp;
  <a href="#features">Features</a> &nbsp;·&nbsp;
  <a href="#playstyles">Playstyles</a> &nbsp;·&nbsp;
  <a href="#campaign-bases">Campaign bases</a> &nbsp;·&nbsp;
  <a href="#build-from-source">Build from source</a>
</p>

![The Faction page with campaign rules, Liu Bei's Unity chosen as the Warlord playstyle, and the campaign preview showing the founder in front of the faction's flag](docs/media/faction-identity.jpg)

TW3K Faction Creator is a desktop editor that builds a ready-to-play mod pack for Total War: THREE KINGDOMS. Pick a playstyle and a starting city, create a founder from scratch or copy a historical one, and bring up to 99 officers to your court. You can set every officer's career, skill tree, traits, equipment, starting retinue and relationships. The editor reads your installed game and Workshop mods, so what you see matches what you'll get in the campaign.

## Download

| Platform | Download | Notes |
| --- | --- | --- |
| **Windows** 10 or 11 (x64) | [**tw3k-faction-creator.exe**](https://github.com/catennacio/tw3k-faction-creator/releases/latest/download/tw3k-faction-creator.exe) | One file, no installer. |
| **macOS** 11 or later (Apple Silicon) | [**TW3K-Faction-Creator-macOS-arm64.zip**](https://github.com/catennacio/tw3k-faction-creator/releases/latest/download/TW3K-Faction-Creator-macOS-arm64.zip) | Unzip and move **TW3K Faction Creator.app** to **Applications**. |

All versions and release notes are on the [Releases page](https://github.com/catennacio/tw3k-faction-creator/releases).

The macOS app has an ad hoc signature rather than an Apple Developer ID. The first time you open it, Control-click the app, choose **Open**, then confirm. If macOS still refuses, run this once:

```bash
xattr -dr com.apple.quarantine "/Applications/TW3K Faction Creator.app"
```

The app checks for new releases at startup. When one is available, click **Update to v…** in the sidebar. On Windows the update installs when you close the app; on macOS click **Quit to install**.

### Finding the game

The editor finds Total War: THREE KINGDOMS in your Steam libraries, including Steam installed in CrossOver, Whisky or Wine bottles on a Mac. If it can't, click **Game folder…** in the sidebar and choose the game's install folder. The sidebar shows **Game connected** once it has loaded the game's data.

## Quick start

1. **Faction.** Choose the campaign base (**Vanilla**, **TROM** or **190 Expanded**) and a **Sect**, **Bandit** or **Warlord** playstyle. Name your faction and pick its banner colours.
2. **Founder.** On **Court**, create a founder, choose one from your **Officer Library**, or copy a historical character. Set their portrait, class, attributes, career, skills, traits and equipment.
3. **Court.** Add custom officers or recruit historical ones, up to 99 in all.
4. **Relationships.** Make officers spouses, parents and children, friends, Oathsworn, rivals or nemeses.
5. **Settlement.** Pick your starting city or county on the 190 CE map.
6. **Review & export.** Check the summary, then click **Export mod pack**. Enable the pack in your mod manager, above the campaign base it was built for, and start a new 190 CE campaign.

Click **Save project…** to keep your choices as a JSON file. The editor reopens your last project the next time you launch it.

## Features

### Faction and campaign rules

**Faction** is where you set up the campaign your faction plays in.

- **Campaign base:** switch between **Vanilla**, **TROM** and **190 Expanded** at any time. Before you confirm, the editor shows what changes: if your starting city isn't in the other campaign you pick a replacement, and it lists equipment that will be unequipped and anything else to review before export.
- **Sect Mode:** hold one commandery and research paid alternatives to imported building materials. For a Warlord, it limits your territory to one commandery. Turn it off for unrestricted expansion. A summary under the playstyle shows the mechanic, the victory condition and the territory rule you've chosen.
- **Playstyle:** play as a **Sect**, a **Bandit** or a **Warlord** (see [Playstyles](#playstyles)).
- **Banner:** name your faction, or click **Reroll** for a random name that suits the playstyle. Pick primary and secondary colours, or one of five ready-made palettes.
- **Starting gold:** set your treasury on the first turn, up to 1,000,000,000. Leave it empty to keep the game's amount.

The **campaign preview** beside the settings shows your founder in front of the faction's flag, in your banner colours, with the faction name and starting city. It updates as you edit. Press and hold the founder to bring the flag to the front and read the faction name written down it.

<table>
  <tr>
    <td width="50%"><img src="docs/media/flag-preview.jpg" alt="Campaign preview with the founder standing in front of a blue and white flag"></td>
    <td width="50%"><img src="docs/media/flag-raised.jpg" alt="The same preview while held: the flag is in front, with Way of the Heaven written down it one word per line"></td>
  </tr>
</table>

#### Warlord playstyles

Choose **Warlord** to found a new faction that plays by an existing warlord's rules. Warlords are grouped as **Han**, **Bandit**, **Yellow Turban**, **Nanman** and **194**, and each card shows the warlord's portrait, focus and a one-line description.

For example, pick **Liu Bei** from **Han**, as in the screenshot at the top. Your faction uses his **Unity** mechanic: unify other factions, integrate Han settlements and recruit Yi archers. Victory follows his campaign progression.

Warlords under **194** come from the later 194 CE start. For example, pick **Lü Bu**:

- **Focus:** Momentum. Build Momentum by winning battles with your faction leader, and enslave captives to press on.
- **Brought to 190 CE:** Lü Bu is normally playable only in the 194 CE campaign. The editor reads his faction from the 194 CE start and brings his mechanics, recruitment, reforms and buildings into your 190 CE campaign, along with his campaign feature script.
- **Your court:** your characters follow Han culture rules, since the 194 CE leaders are Han Chinese.
- **Victory:** follows Lü Bu's campaign progression.

Your founder and officers are still your own: Lü Bu's mechanics are applied to your faction, not to him. Warlord playstyles need the DLC that supplies the warlord's mechanics, and some faction-specific panels and scripted actions are experimental.

### Your court at a glance

![The Court page showing the founder and officers with attributes, traits and equipment](docs/media/court.jpg)

**Court** shows your founder and every officer as a card with their class, age, five attributes, traits and equipped items. Search the court, filter by class, and sort by total or by any attribute. Turn on **Lv10** to compare officers as they'll be at level 10.

### Character sheet

![A founder's character sheet with equipment slots, attributes, traits and skill tree](docs/media/character-sheet.jpg)

Click an officer to open their character sheet. It shows the full-length portrait, all five equipment slots, attributes in **Romance**, **Records** or **Lv10**, traits, and two tabs:

- **Skills** shows the officer's skill tree as the game lays it out.
- **Military** shows their retinue, with each unit's stats, abilities and unit type. Units come from the game and your installed mods.

### Hover for details

Hover over almost anything on the character sheet to see what it does in the campaign.

<table>
  <tr>
    <td width="50%"><img src="docs/media/tooltip-item.jpg" alt="Ancestral Pledge tooltip with damage, attack rate, attribute bonuses and the Fireborn set bonus"></td>
    <td width="50%"><img src="docs/media/tooltip-skill.jpg" alt="Unity of the Suns skill tooltip with its bonuses, linked skills and the ability card it grants"></td>
  </tr>
  <tr>
    <td><strong>Items:</strong> damage, attack rate, attribute bonuses, granted abilities and set bonuses, as on the game's item card.</td>
    <td><strong>Skills:</strong> bonuses, linked skills and the ability the skill grants, with when it's active, its effects and range.</td>
  </tr>
  <tr>
    <td><img src="docs/media/tooltip-unit.jpg" alt="Imperial Lancer Cavalry unit card with tier, cost, upkeep, role, abilities and combat stats"></td>
    <td><img src="docs/media/tooltip-attribute.jpg" alt="Instinct tooltip breaking the total into base, career, traits and equipment, with its campaign effects in 190 Expanded"></td>
  </tr>
  <tr>
    <td><strong>Retinue units:</strong> the full unit card with tier, cost, upkeep, role, abilities and combat stats, read from the game and your mods.</td>
    <td><strong>Attributes:</strong> where the total comes from (base, career, traits, equipment) and what it does in the selected campaign.</td>
  </tr>
</table>

Set names light up when a set bonus is active.

### Edit any officer

![The officer editor with class chips, a Legendary toggle and base attribute steppers](docs/media/officer-editor.jpg)

Click **Edit** to change an officer:

- **Class and Legendary status:** pick any of the five classes and turn **Legendary** on or off.
- **Base attributes:** each one sits beside its class default, so you can always see what you changed.
- **Info:** names, character title, starting age (18–80), gender and voice.
- **Starting rank:** officers start with every skill point their rank awards.

![Editing Instinct's base value: hovering its + button highlights it and shows where the 146 total comes from, from the base, career, traits and equipment, plus its campaign effects](docs/media/attribute-stepper.jpg)

Use **−** and **+** beside each attribute to change its base value, or click the number to type one. While you adjust it, hover over the row to see the total add up from the base, career, traits and equipment, along with what the attribute does in the selected campaign. The card stays open while you click, so you can watch the total change.

![Personal details with family and given names, a character title, starting age, gender and the voice set to Automatic](docs/media/personal-details.jpg)

**Info** opens **Personal details**. **Roll** suggests a random family or given name. The founder's character title appears on the campaign selection and loading screens. Leave the voice on **Automatic** to match the officer's element and gender, or pick any in-game voice, such as Liu Bei's, and press **Play** to hear it first.

### Careers

![The Career picker hovering The Burning Heart while Tempestuous General stays selected](docs/media/career-picker.jpg)

Choose from all 1,397 careers in the selected campaign. Search by name, stat or bonus (for example, *reduced faction-wide army upkeep*), filter by stat or effect, scope and modifier, and sort by name or by **Highest total points** to find the strongest careers first. **Reset filters** clears everything at once. Each card shows the career's historical owner, number of effects, points and headline bonus.

Hover over a career to see all its effects, so you can compare it with the selected career in the panel on the right. That panel says when each effect applies, for example only while the officer is prime minister, heir or faction leader. **Use class default** returns to the class's own background.

### Traits

![The Traits picker with Determined, Energetic and Committed selected, hovering Agile to show its effects](docs/media/traits.jpg)

Give each character up to three starting traits, including one physical trait, or leave them empty to keep the campaign's defaults. All 122 traits come from the selected campaign, with their icons, element, Good or Bad rating, points and effects. Filter by element, stat or effect and scope, or search by name. Hover over a trait to see its full effects and quote, and click a selected trait's **×** to remove it. The campaign's class restrictions and trait conflicts apply.

### Skill trees

![The Skill tree editor with filters, a skill list and the officer's tree](docs/media/skill-tree.jpg)

Start from a class or historical tree template, such as Gan Ning's Vanguard tree, then select any node to swap in another skill. Filter skills by kind, ability type, unlock condition, scope, element or officer. Each skill shows how it activates, what it affects and its effects from your installed mods. **Compare original** shows the node you replaced. Romance and Records keep separate trees, and the editor checks unlock paths, ranks, starting points and duplicates.

### Equipment

![The Weapon picker with item cards, set bonuses and the equipped item's stats](docs/media/equipment.jpg)

Item cards look like the game's own, with damage, attack rate, attribute bonuses, granted abilities and set membership. Filter by class, weapon type, game mode, rarity and binding. **Can equip** limits the list to what this officer can use. Personal items name their owner, and set bonuses show which pieces you have and what's still missing. In 190 Expanded the picker shows the MTU mod's equipment icons.

### Starting retinue

![The Military picker with six units in the retinue, a searchable unit list and the Azure Dragons unit card](docs/media/retinue.jpg)

In Edit mode, open the **Military** tab and click a retinue slot to choose the units an officer brings to the campaign, up to six. Search by name, filter by type, element and tier, and sort by tier, cost or upkeep. Click a unit to see its full card, then click **Add to retinue**. Click **×** on a slot to remove a unit, or **Use class default** to go back to the class's own retinue. Your founder starts the campaign leading the chosen units, and officers bring theirs when they join.

### Historical officers

![Recruit historical officers, showing Zhao Yun with his attributes, traits and gear](docs/media/recruit-historical.jpg)

**Recruit historical** lists every character in the campaign as a card you can search, filter by class and sort. Living officers join with their equipment and history. Absent and deceased characters are summoned as adults. Turn on **Start underage recruits as adults** to have children serve from turn one. Click a card to open the character read-only.

The **Officer Library** keeps every character you create across all projects. From there you can create an officer from scratch, **Copy historical** to make an editable copy of a historical character, clone or delete characters, and **Make founder** to promote one. When you change a library character, every project that uses them picks up the change.

### Relationships

![The Relationships page with tie types and a searchable list of 1,092 characters](docs/media/relationships.jpg)

Link your founder, officers and any historical character as **Spouse**, **Parent → child**, **Friends**, **Oathsworn**, **Rivals** or **Nemeses**. Give two officers the same parent to make them siblings. Your choices replace the pair's starting history in a new campaign.

### Settlement

![The 190 Expanded map with warlord portraits, your flag on Haihun and the Poyang commandery highlighted](docs/media/starting-settlement.jpg)

Choose your starting city or county on the 190 CE map, or search by name, owner or settlement type. Your faction's flag, marked with its initials, sits on the settlement you pick, beside a label with the commandery and the settlement's name. The panel beside the map shows its type, building level, commandery size and owner, plus the other settlements in its commandery. Lines link the commandery's city to its counties so you can see the whole network.

- **Markers:** a gate marks each city you can choose and a smaller hut marks each county. A blue ring marks a commandery with 2 counties, and a violet ring marks one with 3 or more.
- **Filters:** choose who holds a settlement (**Unoccupied**, **Han Empire** or **Rebel-held**), whether to show cities, counties or both, and the commandery's size (1, 2, or 3+ counties). Turn on **Warlords** to see each faction's leader on the map.
- **Moving around:** pinch or use the mouse wheel to zoom. Scroll with two fingers or drag to pan. Clicking a settlement in the list centres the map on it, and the arrow tab on the map's edge hides the panel to give the map more room. The **?** button explains the markers.

![A hover card for the Lean county in the Poyang commandery](docs/media/settlement-hover-card.jpg)

Hover over any marker for its details. Settlements show their level, commandery size and owner, warlord pins show their leader and territory, and towns you can't start in are marked as unavailable. In 190 Expanded the map includes Korea, the northwest and the other added regions.

### More

- **Portraits:** browse male and female artwork for the selected campaign, or a Workshop art pack. Packs that need it are listed as dependencies of your export.
- **Text size:** choose 100%, 110%, 125% or 150% in the sidebar.
- **Your data carries over:** projects, the Officer Library and settings from Sect Forge move across automatically on first launch.

## Playstyles

| **Sect** | **Bandit** | **Warlord** |
| --- | --- | --- |
| Grow Influence through doctrines and chapters. Collect donations, fund congregations and send war chests to a patron. | Expand the Bandit Network, unlock capped recruits and take timed raid contracts. | Play one of 26 warlords' mechanics (Han, Bandit, Yellow Turban, Nanman and the 194 CE starts) as a new faction. |
| 36 reforms across community, defence and patronage. | 36 more reforms across raiding, recruitment and strongholds. | The warlord's culture, recruitment, reforms, buildings and faction rules. |
| **Victory:** your patron claims an imperial throne. | **Victory:** **Sack and Withdraw** in 30 different commandery cities. | **Victory:** follows the warlord's campaign progression. |

<details>
<summary><strong>How Sects and Bandits play</strong></summary>

**Sect.** Envoys reveal the seats of active factions at the start. In **Diplomacy → Trade and Marriage**, offer **Make Regular Payments** as the only term. After the warlord accepts, confirm them in **Choose a Patron** on your next turn. To switch patrons, make a fresh offer to another warlord. Endow up to five chapters: each grants 6 Influence at once and 1 every three turns. Influence brings background income, diplomacy with all factions, character satisfaction and prestige at 25, 75, 150, 225 and 300. Sect ranks end at Duke or Duchess.

**Bandit.** Each new sack earns 5 Influence. You lose 1 per turn, and 5 when a fence's contract expires. At 10, 25 and 50 Influence you gain +5%, +10% and +20% looting income. Market Fences can offer a five-turn contract after your first sack; your armies move less while it's open.

Sects can upgrade a **Meeting Hall** for Influence and culture income. Bandits can upgrade a **Fences' Den** for banditry income and supplies. In TROM, build a **Wayside Shrine** or **Hidden Stash** in an owned minor settlement.

**Sect Mode** is on by default for Sects and Bandits. You hold every settlement in one commandery; taking territory elsewhere moves your base and leaves your old holdings as ruins. **Supply Contracts** or **Smuggler Contracts** let upgrades skip material requirements for a higher cost. Turn Sect Mode off for unrestricted expansion. Warlords default to unrestricted expansion.

</details>

Warlord playstyles need the DLC that supplies the warlord's mechanics. Some faction-specific panels and scripted actions are experimental.

## Campaign bases

### Vanilla

Works with the base game's 190 CE campaign and 88 starting settlements. The export is named `tw3k_fc_<name>_vanilla.pack`.

### TROM 5.2

Install both TROM Workshop parts and choose **TROM** on **Faction**. Enable the exported `!tw3k_fc_<name>_trom.pack` above both parts.

### 190 Expanded

Install [190 Expanded's Extra Regions](https://steamcommunity.com/sharedfiles/filedetails/?id=3240150507) and [190 Expanded Factions & Characters](https://steamcommunity.com/sharedfiles/filedetails/?id=2875547086) with their requirements, then choose **190 Expanded** on **Faction**. Enable the exported `!!!tw3k_fc_<name>_190e.pack` above both.

Enable one exported faction pack at a time, and close the game before overwriting a pack. Other mods that replace the same campaign start or research screen can conflict. When your court needs extra copies of limited equipment, the pack may include an adjusted `campaigns/ceo_data.ccd`, so give it higher priority than its campaign base.

Exports go to `%LOCALAPPDATA%\TW3KFactionCreator\mods` on Windows and `~/Library/Application Support/TW3KFactionCreator/mods` on macOS. You can choose another folder on **Review & export**.

## Build from source

TW3K Faction Creator is a native app written in Rust with GPUI. It writes packs with an embedded `rpfm_lib` and the bundled scenario and database definitions.

### Windows

1. Install the stable Rust MSVC toolchain.
2. In Visual Studio Build Tools, select **Desktop development with C++**, the **MSVC x64/x86 build tools** and a **Windows 10 or 11 SDK**.
3. In an **x64 Native Tools Command Prompt for VS**, run:

```bat
cargo build --locked --release --bins
.\target\release\tw3k-faction-creator.exe
```

### macOS

Install Rust with `rustup` and the Xcode command-line tools, then run:

```bash
sh macos/build-app.sh
```

This builds, ad hoc signs and installs **TW3K Faction Creator.app** to `~/Applications`.

### Releases

The **Build Windows app** and **Build macOS app** workflows under **Actions** build both downloads. For a release, run `pwsh -File tools/update-manifest.ps1` and upload the generated `tw3k-faction-creator-update.json` with `tw3k-faction-creator.exe` and `TW3K-Faction-Creator-macOS-arm64.zip`. The package version in [Cargo.toml](Cargo.toml#L3) sets the version shown in the app.

<details>
<summary><strong>Command-line exports</strong></summary>

```powershell
.\target\release\tw3k-faction-creator-cli.exe build configs\jade_crane_society.json
```

Use `--game` to choose the installation and `--output` to choose the export folder. Run `traits` or `portraits --pack <file>` to look up trait and portrait keys. The easiest way to get a project file is **Save project…** in the editor.

| JSON field | Value |
| --- | --- |
| `variant` | `"sect"`, `"bandit"` or `"warlord"`. Defaults to `"sect"`. Older projects with `"cult"` still load as `"bandit"`. |
| `warlord` | Source faction key for `"warlord"`, such as `"3k_main_faction_kong_rong"`. |
| `startingGold` | Optional treasury on the first turn, up to 1,000,000,000. Omit to keep the game's amount. |
| `sectMode` | `true` for the one-commandery rules. Defaults to `true`. |
| `tromCompat` | `true` to build against TROM 5.2. |
| `founderAge` | Starting age from 18 to 80. Defaults to 18. |
| `founderTitle` | Optional title shown on campaign selection and loading screens, up to 64 characters. |
| `legendaryFounder` | Makes the founder unique and adds 80 to the class's main attribute. Defaults to `false`. |
| `founderAttributes` | Optional values from 5 to 200 keyed by `authority`, `expertise`, `resolve`, `instinct` and `cunning`. |
| `startingCareer` | Optional career key, such as `3k_main_ceo_career_historical_zhao_yun`. |
| `skillTrees` | Optional `romance` and `records` entries, each with a `preset` skill set key and optional `replacements` from original node keys to new skill keys. |
| `officers` | Up to 99 officers with `surname`, `forename`, `subtype`, `female` and optional `age`, `artSet`, `portraitPack`, `legendary`, `attributes`, `startingCareer`, `startingTraits` and `startingAncillaries`. |
| `historicalOfficers` | Historical character template keys. These share the 99 places with custom officers. |
| `adultHistoricalRecruits` | Start underage historical recruits at age 18. Defaults to off. |
| `relationships` | Links such as `{"first":"founder","tie":"oathsworn","second":{"officer":0}}`. Use `{"historical":"<template key>"}` for a campaign character. Ties: `spouse`, `parent`, `friend`, `oathsworn`, `rival`, `nemesis`. |
| `artSet`, `portraitPack`, `portraitModel` | Portrait key, optional source pack path, and `male` or `female` model for Workshop art without a character record. |
| `subtype`, `startRegion` | Class and starting region keys, such as `3k_general_metal` and `3k_main_yizhou_island_capital`. |
| `startingTraits` | Trait keys, such as `3k_main_ceo_trait_personality_brave`. |
| `startingAncillaries` | Map of `weapon`, `armour`, `mount`, `accessory` and `follower` to item keys. |

</details>

## Credits

TW3K Faction Creator began as a fork of [Sect Forge](https://github.com/Borderliner/sect-forge) by Borderliner. The bundled database definitions are from [RPFM Schemas](https://github.com/Frodo45127/rpfm-schemas) under the [MIT license](src/data/rpfm-schemas.LICENSE).

Total War and Total War: THREE KINGDOMS are trademarks of SEGA and Creative Assembly. This is an unofficial fan-made tool, not affiliated with or endorsed by them.
