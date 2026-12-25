# Engine data

These YAML files are the one home of the words a model is handed and the
tables a rule reads. `src/data.rs` compiles them in and reads them, and no
string in them is retyped anywhere else. They were first copied from the
game repository, [renderedstep/server](https://github.com/renderedstep/server),
directory `config/engine/`; they are owned here now, and the game keeps no
copy of them: it reads these same bytes through its extension, which is
built against the commit it pins (`data::files`).

| File | Read by |
| --- | --- |
| `playthrough/grammar.yml` | `grammar`: the fixed grammar's verb table |
| `playthrough/classifier/request.yml` | `cascade`: the wording of a System One request |
| `playthrough/classifier.yml` | `classifier`: the classifier's instructions |
| `scene/generator.yml` | `arrival`: the arrival writer's instructions |
| `scene/narrator.yml` | `narration`: the narrator's instructions, what each kind of turn is, and the ask on a turn whose put on, take off, pick up or put down the game told in its own line (tell only what else happened) |
| `scene/ending.yml` | `turn`: the instructions the last paragraph of a game is written under |
| `location/generator.yml` | `realization`: the room writer's instructions |
| `character/desires.yml` | `realization`: the desire block's extra lines for a roomful |
| `item/inscriber.yml` | `turn`: the instructions the words on a readable thing are written under |
| `playthrough/volition/weights.yml` | `turn`: how heavily each person's pursuit weighs each act on volition's die, and, in a game the player narrates, how heavily the protagonist's weighs each act the game may choose for them (`turn::chooser`) |
| `playthrough/volition/speech.yml` | `turn`: how often each person's pursuit speaks up unasked on the speech die, and what bounds it |
| `physics.yml` | `room`, `turn`: the bulk and thrown-damage tables a throw reads; `carry`: what a body can hold and where |
| `location/kind.yml` | `kind`: what sort of place a room may be, how cluttered, and the sort each room of a building is dealt; `schemas` offers the first two to the exits call and the buildings to the place call |
| `location/size.yml` | `layout`: how big a room that stands on its own is, a band of paces for each side by its sort and a default for a room with no sort; no model reads it |
| `location/town.yml` | `town`: the building each lot of a town is dealt, by weight, every one a building of `location/kind.yml`; the kind reaches the room writer only as the lot's engine-written teaser ("A house in Thornwick.") and name; and `map_creator`: the closed lists the map creator picks a drawn town's size, pattern, quarters' trades and places, and landmarks from, each row the bands and tables the engine rolls from |
| `item/kits.yml` | `kit`: what stands in a room of each sort, what lies on or in each fixed piece in plain view, the small stuff each density lies about, what lies inside each closed piece, and the parts each piece is born with and how hard they hold; `turn` furnishes a room from it as the room is realized, and `realization` states what it wrote, less the parts; `turn` draws a closed piece's inside from it the first time anybody searches it, and takes a hold's penalty off strength when somebody tries to break a part off; `material` reads what each material settles and the names a kit writes with it, and `divide` how each tears or smashes and what that leaves; and the place on a body each thing that can be worn is worn on, which a kit row is written with; and the floor each piece takes up past one pace by one, which `footprint` reads for placement, the backfill and the doctor |
| `item/wear.yml` | `wear`: the closed list of places on a body a thing is worn on, and which place lies under which; the doctor reads it (`wear::findings`), `room` reads it for what can be put on or taken off now, and so do `item/kits.yml`'s `wear` table and the `wear` vector portion |

Their comments name files in the game repository, where the reasons for
each value were first written.

Edit them here, and run `cargo test`: the `grammar`, `cascade` and
`kept_requests` vector portions read through them, and a portion this
engine owns is blessed again (`vectors/README.md`). A change to a file the
game's own code also reads -- world creation writes rooms and their opening
arrivals with `location/generator.yml`, `location/kind.yml`, `item/kits.yml`,
`character/desires.yml` and `scene/generator.yml` -- reaches it when the game moves its pin, and moves
the digests its benches print; the game's `rake eval:prompt_digest`,
`eval:classifier_digest` and `eval:realization_digest` are how a change is
seen there.

Some wording the builders send lives in the module that builds the request
rather than in a data file (the schema descriptions, the narration and
character contexts, most of the room writer's and the character pass's
prompts), because its shape is code.

`physics.yml` has always been this engine's: `src/data.rs`
(`physics()`) declares its shape and refuses any other. Its `bulk` and
`thrown_damage` tables are what a throw reads (`room`, `turn`), and its
`gravity`, `fall_die` and `fall_save` what a fall reads (`physics`, `turn`),
and its `fragility`, `break_die`, `height_step` and `surface` what a break
reads (`physics`, `turn`), and its `throw_range`, `throw_reach_per_strength`
and `throw_reach_cap` what a throw's range reads (`physics`, `turn`), and its
`carry` what a body can hold and where (`carry`). Edit it here, run
`cargo test`, and bless the `physics`, `breakage`, `range` and `carry`
vector portions (`vectors/README.md`).
