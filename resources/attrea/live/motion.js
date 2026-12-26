// All angles in degrees, all times in seconds. A pose is independent of frame rate.
const Motion = (() => {
  const duration = 12;
  const clamp = (x, low = 0, high = 1) => Math.min(high, Math.max(low, x));
  const mix = (a, b, weight) => a + (b - a) * weight;
  const wave = (time, period) => Math.sin(time * 2 * Math.PI / period);

  function ease(t, from, to) {
    const x = clamp((t - from) / (to - from));
    return x * x * (3 - 2 * x);
  }

  // Attack, hold, release. Eyes lead a turn and lids close faster than they open.
  function cue(t, start, peak, end, release) {
    return ease(t, start, peak) * (1 - ease(t, end, release));
  }

  function blink(t, start) {
    return cue(t, start, start + .075, start + .115, start + .245);
  }

  // [time of vowel, jaw opening, lip rounding]. Leave rests between phrases.
  const line = [
    [.10, .45, .05], [.34, .94, .36], [.58, .38, 0],
    [1.01, .53, 0], [1.24, .83, .14], [1.48, .58, 1], [1.67, .27, .32],
  ];
  const retort = [[.1, .9, .04], [.34, .58, .9], [.68, 1, .12]];

  function speech(t, syllables) {
    let open = 0, round = 0;
    for (const [at, height, shape] of syllables) {
      open += height * cue(t, at - .1, at, at + .028, at + .16);
      round += shape * cue(t, at - .13, at, at + .025, at + .15);
    }
    return { open, round };
  }

  // The same actions can be held as expressions or performed in sequence.
  function performance(mode, t) {
    const reel = mode === 'showreel';
    const angry = reel ? cue(t, 4.82, 5.1, 6.62, 7.24) : Number(mode === 'mad');
    const sad = reel ? cue(t, 6.93, 7.72, 9.16, 9.88) : Number(mode === 'sad');
    const smile = reel ? cue(t, 9.54, 10.1, 11.18, 11.92) : Number(mode === 'smirk');
    const peek = cue(t, .37, .82, 1.36, 2.12);
    const alert = reel ? cue(t, 4.19, 4.39, 4.68, 4.96) : 0;
    const tilt = reel ? cue(t, 1.36, 1.87, 2.23, 2.69) : 0;
    const emphasis = reel ? cue(t, 3.02, 3.24, 3.52, 4.16) : 0;
    const snap = reel ? cue(t, 4.87, 5.08, 5.12, 5.53) : 0;
    const shake = angry * wave(t - 5.2, .72) * cue(t, 5.2, 5.46, 5.92, 6.48);
    const sigh = sad * cue(t, 7.24, 8.19, 8.28, 9.57);
    const wink = (reel || mode === 'smirk') ? cue(t, 10.22, 10.34, 10.61, 10.89) : 0;
    let voice = speech(t - 2.23, line);
    if (reel && t >= 4) voice = speech(t - 5.34, retort);
    if (mode === 'talk') voice = speech((t + .02) % 3, line);
    if (!reel && mode !== 'talk') voice = { open: 0, round: 0 };
    const blinkBoth = Math.max(blink(t, .83), blink(t, 2.0), blink(t, 4.01),
      blink(t, 6.89), blink(t, 9.38), blink(t, 11.51), .99 * cue(t, 7.58, 7.83, 8.11, 8.5));
    const aside = cue(t, .27, .38, 1.38, 1.51);
    return {
      angry, sad, smile, wink, alert, blink: blinkBoth,
      brow: tilt + .48 * emphasis + .24 * peek,
      open: voice.open + .47 * alert,
      round: voice.round + alert,
      gazeX: -.96 * aside + .41 * emphasis + .70 * alert - .96 * sad + .18 * smile,
      gazeY: -.15 * aside - .75 * alert + .74 * sad - .23 * smile,
      yaw: -.71 * peek + .5 * tilt + .29 * emphasis + .64 * alert
        + .81 * angry + .31 * shake - .85 * sad + .18 * smile,
      pitch: -.34 * peek - .24 * tilt + .45 * emphasis - .83 * alert
        + .36 * angry + .59 * snap + .82 * sad + .18 * sigh - .43 * smile + .45 * wink,
      roll: -2.7 * peek + 5.4 * tilt - 2.5 * emphasis + 3 * alert
        + 8.4 * angry + 1.5 * shake - 5.2 * sad - 3.6 * smile - 2.6 * wink,
      lean: -.27 * alert + .45 * angry + .54 * snap - .25 * sad + .16 * smile,
    };
  }

  function blend(a, b, weight) {
    const result = {};
    for (const key of Object.keys(a)) result[key] = mix(a[key], b[key], weight);
    return result;
  }

  // Playhead and breathing clock are separate so a mood change never resets a breath.
  function pose(mode, time, clock = time, input = {}, showreel) {
    const t = ((time % duration) + duration) % duration;
    // A custom reel replaces the scripted acting before interactive input
    // and follow-through. Unspecified channels start in the idle pose.
    const acting = mode === 'showreel' && showreel?.(t, cue, blink);
    const p = acting ? { ...performance('idle', t), ...acting } : performance(mode, t);
    const { x = 0, y = 0, look = 0, tap = -1 } = input;
    const perk = cue(tap, 0, .13, .17, .45);
    const wink = cue(tap, .18, .31, .56, .8);
    const grin = cue(tap, .12, .37, .66, 1.14);
    p.angry *= 1 - grin;
    p.sad *= 1 - grin;
    p.smile = Math.max(p.smile, grin);
    // Keep an automatic blink from closing the other eye mid-wink.
    p.blink *= 1 - cue(tap, 0, .1, .78, 1.03);
    p.wink = Math.max(p.wink, wink);
    p.alert = Math.max(p.alert, perk);
    p.breath = wave(clock, 4) + .13 * wave(clock, 2);
    p.sway = wave(clock, 6);
    p.gazeX = mix(p.gazeX, x, look);
    p.gazeY = mix(p.gazeY, y, look);
    p.yaw = clamp(p.yaw * (1 - .5 * look) + .86 * x * look + .065 * p.sway, -1, 1);
    p.pitch = clamp(p.pitch * (1 - .42 * look) + .82 * y * look
      + .074 * p.breath - .72 * perk + .45 * wink, -1, 1);
    p.roll += 1.55 * p.sway + look * x * 2 - 5 * wink;
    p.lean += .14 * p.breath + .32 * wink;
    return p;
  }

  // A damped follow-through curve from delayed samples of the same gesture.
  // This keeps scrubbing and offline rendering identical to live playback.
  function follow(now, recent, earlier, clock = 0) {
    const trail = key => now[key] - .65 * recent[key] - .35 * earlier[key];
    return {
      ...now,
      // Body cycles follow elapsed seconds, independent of expression blending.
      clock,
      swing: clamp(5 * trail('yaw') + .69 * trail('roll'), -8, 8),
      bounce: clamp(6 * trail('pitch') + 2 * trail('lean'), -6, 6),
    };
  }

  function sample(mode, time, showreel) {
    // Wrap the breathing clock too, including the two delayed samples at the seam.
    time %= duration;
    const at = t => pose(mode, t, t, {}, showreel);
    return follow(at(time), at(time - .11), at(time - .23), time);
  }

  // Interactive playback uses the same clock in the offline player and the game.
  // The host supplies elapsed seconds only while the portrait is visible.
  function playback(mode, showreel) {
    let clock = 0, start = 0, lastTap = -10, lastMove = -10;
    let current = pose(mode, 0, 0, {}, showreel), previous = null;
    const samples = [{ pose: current, at: clock }];
    const cursor = { x: 0, y: 0 };
    const input = { x: 0, y: 0, look: 0 };

    function delayed(delay) {
      const target = clock - delay;
      for (let i = samples.length - 2; i >= 0; i--) {
        const a = samples[i], b = samples[i + 1];
        if (a.at <= target) return blend(a.pose, b.pose, (target - a.at) / (b.at - a.at));
      }
      return samples[0].pose;
    }

    function advance(seconds) {
      const dt = clamp(seconds, 0, .08);
      if (!dt) return;
      clock += dt;
      const age = clock - start;
      const weight = 1 - Math.exp(-dt * 13);
      input.x = mix(input.x, cursor.x, weight);
      input.y = mix(input.y, cursor.y, weight);
      input.look = mix(input.look, clock - lastMove < 1.7 ? 1 : 0, weight);
      input.tap = clock - lastTap;
      current = pose(mode, age, clock, input, showreel);
      if (previous && age < .32) current = blend(previous, current, ease(age, 0, .32));
      samples.push({ pose: current, at: clock });
      while (samples.length > 2 && samples[1].at < clock - .23) samples.shift();
    }

    return {
      advance,
      frame: () => follow(current, delayed(.11), delayed(.23), clock),
      aim(x, y) {
        cursor.x = clamp(x, -1, 1);
        cursor.y = clamp(y, -1, 1);
        lastMove = clock;
      },
      leave() { lastMove = -10; },
      tap() { lastTap = clock; },
      choose(next) {
        previous = current;
        start = clock;
        lastTap = lastMove = -10;
        mode = next;
      },
    };
  }

  return { duration, pose, follow, sample, blend, ease, clamp, playback };
})();

if (typeof module !== 'undefined') module.exports = Motion;
