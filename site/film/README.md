# The film

`film.html` draws every frame, `render.mjs` turns the frames into a video, and `score.mjs` makes the music. Every cut is on a half-second beat, so change `F` in `film.html`, `CUTS` in `score.mjs` and `PARTS` in `../assets/site.js` together.

The pictures go in `f/`, which isn't in the repository. `../credits.json` says where each one is from. Clips and spinning discs are numbered frames: `sun001.jpg` to `sun060.jpg`, `earth` to 036, `geo` and `cats` to 010, `rats` to 016.

```
node render.mjs sheet      # one still of every shot, in out/
node render.mjs film       # out/master.mp4, without sound
node score.mjs music.wav
```

Cuts stay at two a second or slower: faster flashes can harm people with epilepsy.
