"""Render the spoiler-free inventory produced by the Rust Script parser."""
from pathlib import Path
import json,re
root=Path(__file__).resolve().parents[2]
data=json.loads((root/'target/codex-reading/coverage-inventory.json').read_text('utf-8'))
functions=json.loads((root/'target/codex-reading/coverage-function-names.json').read_text('utf-8'))
properties=json.loads((root/'target/codex-reading/coverage-property-names.json').read_text('utf-8'))
vm=(root/'src/vm.rs').read_text('utf-8')
evalsrc=vm[vm.index('struct Inputs'):vm.index('LiveParser function')]
implemented={f'0x{int(x,16):02x}' for x in re.findall(r'0x([0-9a-f]{2})',evalsrc)}
partial_commands={
 'Flip':'0..38 timed transition state and composition implemented; exact per-wipe visuals, source and difference parameters remain incomplete',
 'Movie':'native player selects one visible movie; media properties incomplete',
 'MovieStop':'audio and video stop work; video fade parameters incomplete',
 'TextIns':'read marks, page handlers, delta history and timings implemented; decoration/layout limits below',
 'PropMotion':'integer interpolation/easing/lifetime, input blocking and sound volume/pause forwarding implemented; remaining visual properties are incomplete',
 'Wait':'deadline, polling and event blocking implemented; hidden-message CLICK waits need broader parity checks',
 'Sound':'playback/volume/pause/fade and @SoundON mute work; auto-close incomplete',
 'MediaPlay':'sound, video and cinema replay implemented',
 'CGCaption':'created as a caption; glyph-atlas rendering incomplete',
 'TileNew':'static bitmap; tile animation incomplete',
 'MapImgNew':'static bitmap; map hit masks incomplete',
 'Button':'click/hover callbacks work; state atlas completeness unverified',
 'MesNew':'layout/styles/history work; some font effects and links incomplete',
 'Caption':'layout/colour/outline/shadow work; arbitrary rotation incomplete',
 'EditNew':'text input works; selection/caret/IME properties incomplete',
 'MemoNew':'text input works; scrolling/caret/IME properties incomplete',
 'SliderNew':'horizontal slider works; orientation/page-step variants incomplete',
 'ScrollbarNew':'vertical arrows and thumb work; horizontal/page-step variants incomplete',
 'GetProp':'stored values work; some derived media/component properties return defaults',
 'SetProp':'stored values work; properties listed partial below have no complete rendering/input effect',
 'SaveCabinet':'component snapshots work; transient effects not fully retained',
 'GameLoad':'port and version-202 original slots restore scene, live text, and audio position; unobserved original component/stream variants are rejected',
}
partial_events={
 'CHANGECG':'live original event handler and timed wipe classes execute; exact visual fidelity and optional flags remain unverified',
 'CREATECG':'live original event handler and timed wipe classes execute; LMT assets and exact visual fidelity remain incomplete',
 'DELETECG':'fade/delete works; other wipe types incomplete',
 'LOCK':'stub: image preloading hint ignored',
 'UNLOCK':'stub: preload release hint ignored',
 'NOREPAGE':'stub: pagination policy hint ignored',
 'REPAGE':'stub: pagination policy hint ignored',
 'PLAYMOVIE':'creates video with PR_PLAYING/WAIT completion; multiple simultaneous videos incomplete',
 'WAITPLAY':'cinema, sound and video PR_PLAYING wait implemented',
 'MOTION':'position/opacity, named motion and INC/DEC easing implemented',
 'PLAYSND':'queue/track registration works; full sound component properties incomplete',
 'PAUSE':'click wait and notify work; text-reveal completion is host managed',
}
full_properties={1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,22,23,26,27,28,30,34,36,37,38,39,40,41,42,44,45,46,48,51,54,72,73,75,79,80,81,83,91,92,99,104,105,106,112,113,114,122,123,124,125,126,128,133,139,141,142,143,144,145,146,147,152,160,161,162,169,170}
partial_properties={29:'sound volume state and native PropMotion forwarding implemented; broader media variants remain incomplete',32:'rotation stored; component rotation rendering incomplete',43:'brightness stored; renderer incomplete',47:'hyperlink callback not fully wired',82:'script writes retained; host pause integration incomplete',84:'hover image stored; state atlas incomplete',85:'pressed image stored; state atlas incomplete',88:'selected flag stored; visual state incomplete',89:'capture mask stored; pixel hit-testing incomplete',98:'scroll index stored; control-specific effects incomplete',119:'clip width stored; source crop incomplete',120:'clip height stored; source crop incomplete',127:'orientation stored; some controls assume a fixed orientation',129:'large-change stored; track page clicks incomplete',135:'animation pause stored; non-cinema animation incomplete',139:'playing property returns default for some media',141:'derived component type incomplete',142:'shadow colour, wrapping and pitch implemented; native checks recorded in result note',143:'font border stored; renderer uses legacy antialias flag',144:'shadow layout and reveal implemented; native checks recorded in result note',146:'native key-up dispatch implemented',147:'native key-repeat dispatch implemented',148:'handle-key flag stored; routing incomplete',151:'overlay flag stored; video layering incomplete',168:'float rotation stored; cinema-only rendering support',171:'capture-mask level stored; pixel hit-testing incomplete'}
lines=['# Script coverage inventory — 2026-12-05','','This is an implementation inventory, not a claim of visual parity. Counts include muted commands and empty property expressions; configured-property counts distinguish explicit values. Property IDs are **1-based** (expression IDs add one). Example locations use stored LSB line numbers. No novel text is emitted.','','Scan: **542 scripts**, **0 parse errors**. Source: `hazama_livemaker::script::Script` and `NovelText` in `examples/coverage_inventory.rs`. Function and property names were read from the original executable’s static symbol tables without executing it. Repeat with `cargo run --offline --release --example coverage_inventory`, then `python notes/codex-tasks/coverage_report.py`.','','Statuses: **full** = implemented for the observed form; **partial** = missing behavior identified; **stub** = deliberately ignored/defaulted; **errors** = parsed but unsupported. Static implementation status does not replace native QA.','','Known renderer ownership constraint: this task does not edit `preview.rs`, `hdpak.rs`, or HD/DPI rendering/scaling/sizing code. Unresolved rendering gaps are explicitly retained below.']
# Avoid path/title text: alias system script files to stable numeric identifiers.
allfiles=sorted(p.name for p in (root/'target/game-data').glob('*.lsb'))
alias={n:f'sys{i:03d}.lsb' for i,n in enumerate(allfiles) if not re.fullmatch(r'[0-9A-F]{8}\.lsb',n)}
for group,rows in data['groups'].items():
 lines+=['','## '+group,'',f'{len(rows)} distinct items; {sum(v[0] for v in rows.values()):,} uses.','']
 for key,(count,at) in rows.items():
  status='full';detail='';name=''
  if group=='commands':
   detail=partial_commands.get(key,'')
   if detail:status='stub' if detail.startswith('stub:') else 'partial'
  elif group=='functions':
   name=functions.get(key,'unknown symbol')
   if key not in implemented: status='errors';detail='no matching runtime function arm'
   elif key in ('0x74','0x88','0x89','0x97'):status='partial';detail='restricted implementation; inspect VM call semantics and host integration'
  elif group.startswith('properties'):
   name=properties.get(key,'dynamic property expression')
   if not key.isdecimal() or int(key) not in full_properties:
    status='partial';detail=partial_properties.get(int(key) if key.isdecimal() else -1,'value stored/defaulted; full rendering/control behavior not implemented')
  elif group=='TpWord events':
   detail=partial_events.get(key,'')
   if detail:status='stub' if detail.startswith('stub:') else 'partial'
  elif group=='TpWord record tags':
   name={'1':'character','2':'divider','3':'break','4':'indent','5':'undent','6':'event','7':'variable','9':'image','10':'history variable'}.get(key,'unknown')
   if key in ('2','4','5','9','10'):status='partial';detail='layout/image/history playback incomplete'
  elif group=='TpWord tokens' and key=='StyledCharacter':status='partial';detail='colour/link/style kept; per-font decoration limits remain'
  elif group=='TpWord speed references':status='partial';detail='host reveal uses script timing; original negative-speed semantics not fully verified'
  elif group=='system variables':
   if key in ('@DisplayModeCount','@DisplayModeIndex','@Fonts','@MidiPort','@MidiPorts'):
    status='stub';detail='constant/default supplied instead of platform state'
  elif group=='system variable writes' and key not in ('@MouseX','@MouseY','@Result','@Temp','@FullScr','@ActiveCompo','@SoundON'):
   status='partial';detail='stored variable; platform side effect incomplete'
  file,sep,line=at.rpartition(':');at=alias.get(file,file)+sep+line
  shown=key if key else '(empty)'
  if len(shown)>90:shown='dynamic expression'
  lines.append(f'- `{shown}`'+(f' ({name})' if name else '')+f': **{status}**; {count:,} uses; `{at}`'+(f'. {detail}' if detail else '.'))
(root/'target/codex-reading/coverage-script-aliases.json').write_text(json.dumps({v:k for k,v in alias.items()},ensure_ascii=False,indent=2),encoding='utf-8')
lines+=['','System-script aliases map to filenames in `target/codex-reading/coverage-script-aliases.json`.','','## Remaining verification','','See `notes/codex-tasks/2026-12-05-full-coverage-RESULT.md` for current audit/native evidence. Every partial/stub/error above remains an explicit gap until implemented and verified.']
(root/'notes/2026-12-05-coverage.md').write_text('\n'.join(lines)+'\n',encoding='utf-8')
print('Wrote inventory:',len(lines),'lines')
