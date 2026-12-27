/* Sample content. Notes come from examples/library at build time; the agent threads,
   some calendar events and the diff below are made up for the mockup. */
const PROJECT='Neighborhood Atlas';

/* {text>where} marks a part of a sentence you can click */
const TASKS=[
  {k:'explore',t:'Explore Castle',s:'prog',due:'Yesterday',late:1,g:PROJECT,d:'Follow the demo trail through every Castle workspace.',
    say:'Due {yesterday at 17:00}. {Alex>person:alex} is on it with {Jamie>person:jamie}, and it takes about {half an hour}.',
    st:[['Open the Library',1],['Search for a note',1],['Try the relationship views',1],['Open the project board',0],['Inspect the example Canvas',0]],rel:['note:tour']},
  {k:'studio',t:'Prepare the Atlas open studio',s:'prog',due:'9 Sep',g:PROJECT,d:'Make the prototype legible and welcoming for an open critique.',
    say:'Due {Wednesday at 16:00}. {Maya>person:maya} is on it with {Sofia>person:sofia}, and it takes about {an hour and a half}.',
    st:[['Print the three core journeys',1],['Add large-text labels',0],['Prepare a quiet feedback station',0],['Link the invitation to the event note',0]],rel:['note:design']},
  {k:'synth',t:'Synthesize walking interviews',s:'blocked',due:'Tomorrow',wait:'model',g:PROJECT,d:'Cluster the first interview notes into themes and open questions.',
    say:'Due {tomorrow at 14:30}, but waiting for {Review the Atlas data model>task:model}. {Alex>person:alex} is on it with {Jamie>person:jamie} and {Maya>person:maya}.',
    then:'Due {tomorrow at 14:30}, and nothing is in the way any more. {Alex>person:alex} is on it with {Jamie>person:jamie} and {Maya>person:maya}.',
    st:[['Remove identifying details',1],['Pull memorable observations',1],['Cluster observations by theme',0],['Add uncertainties to the data dictionary',0],['Share a short readout with Maya',0]],rel:['note:dictionary','note:compass']},
  {k:'venue',t:'Confirm an accessible venue',s:'blocked',due:'18 Sep',g:'Mobile Story Booth',d:'Confirm step-free access, a quiet corner, and transit details.',
    say:'Due {18 September}, but waiting for {the autumn program}. {Amara>person:amara} is on it, and it takes about {45 minutes}.',
    st:[['Send requirements to the venue team',1],['Receive room measurements',0],['Confirm power and transit access',0]],rel:['note:booth']},
  {k:'model',t:'Review the Atlas data model',s:'todo',due:'Monday',g:PROJECT,d:'Test whether the fields preserve uncertainty and consent boundaries.',
    say:'Due {Monday}. {Noah>person:noah} is on it with {Elena>person:elena}. {Synthesize walking interviews>task:synth} is waiting for it.',
    st:[['Test a record with incomplete evidence',0],['Test a private-only observation',0],['Document which fields are optional',0]],rel:['note:dictionary']},
  {k:'listen',t:'Prepare the community listening session',s:'todo',due:'23 Sep',g:PROJECT,d:'Prepare clear, low-pressure materials for the community review.',
    say:'Due {23 September at 15:00}. {Amara>person:amara} is on it with {Jamie>person:jamie}, and it takes about {an hour and a quarter}.',
    st:[['Print a one-page version of the sharing levels',0],['Turn three field observations into cards',0],['Reserve a quiet table and visible exit route',0],['Confirm the facilitation plan with Amara',0]],rel:['note:consent']},
  {k:'recap',t:'Publish Listening Garden recap',s:'done',due:'27 Jun',g:'Listening Garden',d:'Share a consent-safe recap and the lessons carried into the Atlas.',
    say:'Finished {27 June}. {Sofia>person:sofia} did it with {Leo>person:leo}.',
    st:[['Select consented quotes',1],['Export a short audio excerpt',1],['Ask contributors for final approval',1],['Publish the recap',1]],rel:['note:garden']}
];
const STATES={prog:'In progress',blocked:'Waiting',todo:'To do',done:'Done'};

/* key, name, group, sentence, x, y */
const PEOPLE=[
  ['alex','Alex Morgan','Friends','Research lead at {Northstar Labs}, based in {Gdańsk}. A {friend}, and the owner of this library.',0,0],
  ['jamie','Jamie Chen','Coworkers','Service designer at {Northstar Labs}, based in {Gdynia}. A {coworker}.',-172,-78],
  ['maya','Maya Singh','Friends','Visual designer at {Northstar Labs}, based in {Sopot}. A {friend}, on the canvas right now.',150,-104],
  ['amara','Amara Okafor','Friends','Program director at {Harbor Commons}, based in {Gdańsk}. A {friend}.',178,84],
  ['noah','Noah Williams','Coworkers','Data engineer at {Northstar Labs}, based in {Gdańsk}. A {coworker}.',-196,62],
  ['elena','Elena Kowalska','Friends','Urban researcher at {Urban Systems Lab}, based in {Łódź}. A {friend}.',-96,-190],
  ['sofia','Sofia Rossi','Friends','Community host at {Harbor Commons}, based in {Gdańsk}. A {friend}.',286,-22],
  ['leo','Leo Park','Family','Sound artist and {family}. Recorded the {Listening Garden>note:garden}.',30,112],
  ['taylor','Taylor Brooks','Acquaintances','Program officer at {Civic Futures Network}. An {acquaintance}.',116,196],
  ['priya','Priya Nair','Acquaintances','Illustrator. An {acquaintance} from the {Night Market>note:market}.',246,-196],
  ['sam','Sam Rivera','Former coworkers','Strategist based in {Berlin}. You both worked at {Old Studio}.',-262,176],
  ['quinn','Quinn Reed','Former coworkers','Operations consultant. You both worked at {Old Studio}.',-132,246]
];
const EDGES=[['alex','jamie'],['alex','maya'],['alex','amara'],['alex','noah'],['alex','leo'],['maya','sofia'],['sofia','amara'],['noah','taylor'],['taylor','amara'],['priya','maya'],['elena','jamie'],['jamie','noah'],['alex','sam',1],['quinn','sam',1],['alex','quinn',1]];
const PLOT=['Friends','Coworkers','Family','Acquaintances','Former coworkers'];

/* week of 31 August: d = day, a to b = hours */
const EVENTS=[
  {k:'compass',d:0,a:9,b:9.75,t:'Weekly compass',say:'Monday from {9:00} to {9:45}, every week. Just you.',rel:['note:compass']},
  {k:'checkin',d:0,a:11,b:12,t:'Studio check-in',say:'Monday from {11:00} to {12:00}, every week. With {Maya>person:maya} and {Jamie>person:jamie}.',rel:['note:august']},
  {k:'fieldnotes',d:1,a:13,b:14.5,t:'Field notes with Maya',say:'Tuesday from {13:00} to {14:30}. With {Maya>person:maya}.',rel:['note:field']},
  {k:'bench',d:2,a:10,b:11.5,t:'Harbor bench visit',say:'Wednesday from {10:00} to {11:30}. With {Sofia>person:sofia}.',rel:['note:bench']},
  {k:'dict',d:3,a:9.5,b:10.5,t:'Data dictionary review',say:'Today from {9:30} to {10:30}. With {Noah>person:noah}.',rel:['note:dictionary','task:model']},
  {k:'round',d:3,a:15,b:16,t:'Research roundtable',say:'Today from {15:00} to {16:00}, every week until {24 September}. With {Jamie>person:jamie}, {Elena>person:elena} and {Noah>person:noah}.',x:'One strong signal, one contradiction, one assumption to test.',rel:['note:plan','note:dictionary']},
  {k:'readout',d:4,a:10,b:11,t:'Write the readout',say:'Tomorrow from {10:00} to {11:00}. Just you.',rel:['task:synth']},
  {k:'harbor',d:4,a:16.5,b:17.5,t:'Call with Harbor Commons',say:'Tomorrow from {16:30} to {17:30}. With {Amara>person:amara} and {Sofia>person:sofia}.',rel:['task:listen']},
  {k:'free',d:5,a:13,b:17,t:'Kept free',free:1,say:'Saturday from {13:00} to {17:00}. Nothing gets planned here.',rel:[]},
  {k:'walk',d:6,a:10,b:11.5,t:'Harbor walk',say:'Sunday from {10:00} to {11:30}. With {Leo>person:leo}.',rel:['note:walkable']}
];
const DUE=[[2,17,'explore'],[4,14.5,'synth']];
const NOW=14.35;

const THREADS=[
  {k:'cursors',t:'Smooth remote cursors',s:'run',b:'Working for 4 minutes',g:'Running',br:'smooth-cursors',
    say:'Working for {4 minutes} on {smooth-cursors}. {42 lines} added and {11} removed.',
    ask:'Remote cursors jump when the connection stalls. Smooth them out without adding lag when it’s healthy.',
    did:[['Read','presence.rs','0.4 s'],['Read','collaboration.rs','0.3 s'],['Edited','cursor.rs','42 added, 11 removed'],['Ran','cargo xtask check-gpui','1 min 52 s']],
    re:['Cursors now ease only when updates stop arriving. If the last one is less than 80 ms old, the cursor goes straight to the reported position, so a healthy connection gets no added lag.',
      'After a stall it glides to the newest position over 120 ms instead of jumping. I replayed a recorded session with 400 ms gaps and the jump is gone.',
      'One thing to confirm: a cursor that has been silent for five seconds now fades out. Is that what you want?']},
  {k:'pairing',t:'Open the shared project after pairing',s:'wait',b:'Needs your answer',g:'Waiting for you',br:'open-after-pairing',
    say:'Stopped {12 minutes ago} on {open-after-pairing}. It needs {your answer} to go on.',
    ask:'After pairing a phone, open the project that was shared instead of the library list.',
    did:[['Read','pairing.rs','0.2 s'],['Read','project_list.rs','0.5 s']],
    re:['I can do this, but one case needs your call. If a different project is already open on that phone, should pairing switch away from it?'],
    ch:['Switch to the shared project','Ask on the phone','Leave it open']},
  {k:'rows',t:'Cache row heights across zooms',s:'ok',b:'Finished 40 minutes ago',g:'Finished',br:'row-heights',
    say:'Finished {40 minutes ago} on {row-heights}. {18 lines} added and {6} removed.',
    ask:'Scrolling the calendar stutters after zooming. Find out why and fix it.',
    did:[['Read','week.rs','0.6 s'],['Edited','row_cache.rs','18 added, 6 removed'],['Ran','cargo xtask test','2 min 8 s']],
    re:['Row heights were measured again on every zoom step. They are now cached per zoom level and measured once, and scrolling stays at 120 frames a second in my recording.']},
  {k:'race',t:'Stop the worktree removal race',s:'ok',b:'Finished yesterday',g:'Finished',br:'worktree-race',
    say:'Finished {yesterday} on {worktree-race}. {31 lines} added and {4} removed.',
    ask:'Removing two worktrees at once sometimes leaves one behind.',
    did:[['Read','worktree.rs','0.4 s'],['Edited','worktree.rs','31 added, 4 removed'],['Ran','cargo xtask test','2 min 1 s']],
    re:['Both removals read the list before either had written it back. They now take turns, and a test removes twenty at once.']}
];
/* kind, line number, text */
const DIFF=[
  ['','41','fn tick(&mut self, now: Instant) {'],['-','42','    self.pos = self.target;'],['+','42','    let gap = now - self.last_seen;'],['+','43','    if gap > STALL {'],['+','44','        self.glide(self.target, now);'],['+','45','    } else {'],['+','46','        self.pos = self.target;'],['+','47','    }'],['','48','}'],
  ['gap'],
  ['','63','fn seen(&mut self, at: Point) {'],['-','64','    self.target = at;'],['+','64','    self.last_seen = Instant::now();'],['+','65','    self.target = at;'],['','66','}']
];

/* from examples/library/canvas/atlas_project_map.canvas, laid out tighter */
const SLABS=[[0,0,580,478,'Research'],[640,304,500,346,'Make and share']];
const CARDS=[
  {k:'question',x:18,y:46,w:236,h:122,t:'Guiding question',p:'What helps someone feel invited to participate in a neighborhood?'},
  {k:'plan',x:18,y:300,w:236,h:160,note:'plan'},
  {k:'third',x:312,y:104,w:250,h:248,note:'third'},
  {k:'project',x:700,y:0,w:404,h:220,note:'atlas',pic:1},
  {k:'studio',x:658,y:350,w:166,h:128,t:'Atlas open studio',p:'A hands-on critique of the first prototype, 10 September at 17:30.'},
  {k:'principles',x:920,y:350,w:202,h:128,note:'design'},
  {k:'next',x:658,y:532,w:464,h:100,t:'Next checkpoint',p:'Synthesize interviews, test the visual language, invite critique',live:1}
];
/* from, side, to, side, label */
const LINKS=[['question','b','plan','t','shapes'],['plan','r','third','l','feeds'],['third','r','project','l','informs'],['project','b','principles','t','guided by'],['principles','l','studio','r','tested at'],['studio','b','next','t','feedback']];
