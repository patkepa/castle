# Attrea art notes

## Direction

The source is [attrea.png](attrea.png), a transparent 1254 × 1254 sRGB PNG made with OpenAI’s built-in image generator for this project. The hash and face review bounds are in [port.json](../port.json). The final vector drawing is a redraw with more room at the sides and crown for motion. The master has 1254 source pixels per side. The expression samples use the central 748 × 748 face area. Check her silhouette as small as 96 × 96.

The supplied Merwath checkout provided two visual style references, `assets/leaders/orsena/officer-neutral.png` and `assets/leaders/velan/merchant-neutral.png`. The user’s [Project Capricorn reference](https://cyberpunk.cdn.cdpr.app/cosplay-guides/CAPRI_COSPLAY_GUIDE_EN.pdf#page=2) informed the dramatic silhouette, oversize eyes and shadow face. Attrea’s own visual language repeats the Castle doorway, key, star and battlements. The art files contain no external character assets. No separate asset license was supplied.

The browser uses the motion timeline from `assets/leaders/live/motion.js`. The PSD and motion exports use Merwath’s live portrait tools, the Extritto binary writer and the LiviaStage physics template adjusted for Attrea’s hair and key. Merwath was at revision `003e619` when these files were built.

## Character prompt

```text
Create one new game dialogue portrait. Image 1 and image 2 are our own game's STYLE REFERENCES only. Match this precise extremely simplified, boldly graphic angular CARTOON ANIME style. Same chunky tapered black ink, same exaggerated huge expressive eyes and tiny mouth, simple shapes optimized to read at 96px. Same close crop SINGLE CHARACTER ICON on transparent background. No text. NEW design entirely: ATTREA, a mischievous young woman, a ghost who lives in a digital castle. Her design is super stylish, enigmatic, playfully eerie and iconic.
* Her ENTIRE face is jet BLACK, solid shadow void silhouette with pointed chin inset perfectly into a brilliantly white huge spiky bob. No skin tone or nose. TWO simple very large rounded pure white cartoon anime eyes with exaggerated pointed white winged outer eyelash spikes, dark tall slit pupils, single little white four-point glint inside each pupil. Show both eyes in full. Expressive little white eyebrows one raised. Two tiny white square beauty marks under one eye. A tiny wry slightly crooked WHITE smirk. A curious, confident, slightly sleepy and sly glance towards the viewer. Head nearly facing camera with a slight tilt.
* Hair snow WHITE. An ENORMOUS graphic shattered asymmetric fluffy short spiky bob. WILD thick sharp triangular tufts that splay up and out at the sides, like a shock of white lightning with a long crooked lightning lock across forehead between eyes. Tousled and jagged like a cartoon. Simple graphic shadow wedges in cool silver gray. A FEW square displaced white and black pixel chunks floating at the tips where the hair glitches out. No long strands. On viewer right temple a BLACK SIMPLE crenellated three-tower CASTLE keep-shaped barrette with a cutout white arched door. From that pin dangles ONE chunky little black antique key on two links.
* Oversized black graphic flared scarf cape, a strip of bold white crenellations at one edge, single big white four-point diamond star brooch at the throat, narrow shoulders.
* Absolutely flat graphic black and white art, 3 solid colors black, pure white, single cool silver-gray for shadows. NO transparency inside the silhouette. No gradients. Thick black outline. No sketch lines, horns, ears, military gear, hoodie, scenery, background, or other objects. Close-up head and shoulders, HEAD HUGE approx 70% height, torso cropped at bottom, silhouette within square, transparent PNG. Make her striking like a rebellious mysterious digital gremlin with a strong graphic silhouette.
```

## Background plate

[keep.png](../keep.png) is the original landscape from the first Castle portrait study. It was generated using that study’s interface mockup as the composition reference. The astrolabe, stars, logo, fingers, glitch strips and interface controls are separate browser elements.

```text
Create the clean panoramic background plate for the supplied character gallery UI design, identical view and very dark near-black tonal values. Landscape 16:10. REMOVE THE GIRL completely, remove the white circular astrolabe halo and all of its lines, orbits and stars, remove any graphics, typography, portraits, symbols, and user interface elements completely. Reconstruct the dark cloudy smoky sky and misty valley uninterrupted behind where they used to be. Just a beautiful cinematic monochrome nighttime environment painting. Match the reference! Fine illuminated gothic castle at left on a high cliff, its tallest spire at x=19% and y=8%, the whole castle and arched bridge fitting inside the left 28% of the frame. Smaller, much more distant and fainter right castle and aqueduct at x=80%, y=34-44%. Middle very empty, deep graphite mist. Dark rugged mountain crags at left and right emerging like islands in swirling fine silver fog. The lower 40 percent of frame must fade smoothly into near black like the lower corners of the reference. The top 6 percent is almost black. Subtle cool blue undertone to the deep charcoal blacks exactly as reference. Few tiny scattered pale white fireflies suspended in the mist. An elegant richly detailed yet subtle digital fantasy matte painting. No people, no circles, no text, no moon, no watermark, no bars, no perimeter border. EDGE TO EDGE image.
```

## Encounters

The sleeve and gloves are hand-drawn vector paths in `hands.js`. They reuse the cape’s battlements, silver seam and white star. The loose key reuses the barrette pendant with a thin light outline for contrast over the dark cape. The hidden PSD layers share a wrist position of (950, 775). Keep their registration when editing. The forearm stretches toward the elbow while the three hand shapes turn about the cuff. The key pivots at the pinch point on its chain.

The stepped tear, fingertip placements, ripples, ghost pointer, little doorway, emotes and navigation symbols are vector graphics drawn for the preview. The second actor uses the same drawing with separate masks. No new reference images or raster generations were used for this pack.
