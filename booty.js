// Motion for the page. Without it, everything can still be read.
'use strict';

const $ = (find, from = document) => from.querySelector(find);
const all = (find, from = document) => [...from.querySelectorAll(find)];
const calm = matchMedia('(prefers-reduced-motion: reduce)');
let still = calm.matches;
const media = (name) => document.documentElement.dataset.media + name;

// A quick tap still shows its white flash.
addEventListener('pointerdown', (event) => {
  const block = event.target.closest?.('.block, .spine');
  if (!block) return;
  block.classList.add('hit');
  setTimeout(() => block.classList.remove('hit'), 90);
});

// The splash: the paintings of the five systems take turns in the B for as long as it can be seen.
addEventListener('load', async () => {
  if (still) return;
  const art = $('.b-art');
  const first = $('image', art);
  const others = await Promise.all(['naomi2', 'triforce', 'chihiro', 'atomiswave'].map(async (name) => {
    const picture = new Image();
    picture.src = `img/${name}-900.webp`;
    await picture.decode().catch(() => {});
    const image = first.cloneNode();
    image.setAttribute('href', picture.src);
    image.style.visibility = 'hidden';
    art.append(image);
    return image;
  }));
  const pictures = [first, ...others];
  let turn = 0;
  let inView = true;
  new IntersectionObserver(([entry]) => { inView = entry.isIntersecting; }).observe($('.b'));
  setInterval(() => {
    if (!inView || document.hidden) return;
    turn = (turn + 1) % pictures.length;
    pictures.forEach((picture, n) => { picture.style.visibility = n === turn ? '' : 'hidden'; });
  }, 1000);
});

// Five systems, one pulled out.
const systems = all('.sys');
function pull(system) {
  for (const other of systems) {
    const open = other === system;
    other.classList.toggle('open', open);
    $('.spine', other).setAttribute('aria-expanded', open);
    $('.pulled', other).inert = !open;
  }
  // On a phone the one that closes can take the one that opens out of sight.
  if (innerWidth < 900) system.scrollIntoView({ block: 'nearest' });
}
for (const system of systems) $('.spine', system).addEventListener('click', () => pull(system));
$('.random').addEventListener('click', () => {
  const closed = systems.filter((system) => !system.classList.contains('open'));
  pull(closed[Math.floor(Math.random() * closed.length)]);
});

// Films and Geese move while they can be seen, unless somebody stopped them.
const seen = new Set();
const films = all('.film');
for (const film of films) {
  const poster = Object.assign(new Image(), { loading: 'lazy', width: 960, height: 600, alt: film.dataset.words });
  poster.addEventListener('error', () => poster.remove());
  poster.src = media(`${film.dataset.film}.webp`);
  film.append(poster);
}
const geese = $('.geese');
for (const n of [1, 2]) {
  const picture = Object.assign(new Image(75, 123), { alt: '' });
  picture.addEventListener('error', () => geese.remove());
  picture.src = media(`geese-${n}.png`);
  geese.append(picture);
}
const nogames = $('.nogames');
const stops = all('.still');
let laughing;

function covered(film) {
  const next = film.closest('.panel')?.nextElementSibling?.nextElementSibling;
  return next?.classList.contains('panel') && next.getBoundingClientRect().top < 80;
}
function move() {
  for (const film of films) {
    const run = !still && !document.hidden && seen.has(film) && !covered(film) && !$('.tour').open;
    let video = $('video', film);
    if (run && !video) {
      video = Object.assign(document.createElement('video'), { muted: true, playsInline: true, src: media(`${film.dataset.film}.mp4`) });
      video.setAttribute('aria-hidden', 'true');
      video.tabIndex = -1;
      // The picture stays until there is something to show.
      video.style.visibility = 'hidden';
      video.addEventListener('playing', () => { video.style.visibility = ''; }, { once: true });
      // The poster under it is its first picture, so it fades to that and starts again without a jump.
      const loop = video;
      loop.addEventListener('timeupdate', () => { if (loop.duration - loop.currentTime < 0.65) loop.classList.add('over'); });
      loop.addEventListener('ended', () => { loop.currentTime = 0; move(); });
      loop.addEventListener('seeked', () => loop.classList.remove('over'));
      video.addEventListener('error', () => { video.style.visibility = 'hidden'; });
      film.append(video);
    }
    if (run && video.paused) video.play().catch(() => {});
    if (!run && video && !video.paused) video.pause();
  }
  const laugh = !still && !document.hidden && seen.has(nogames);
  if (laugh && !laughing) laughing = setInterval(() => geese.classList.toggle('second'), 180);
  if (!laugh) laughing = clearInterval(laughing);
}
for (const stop of stops) {
  stop.hidden = false;
  stop.addEventListener('click', () => { still = !still; label(); move(); });
}
function label() {
  for (const stop of stops) stop.textContent = still ? 'Start the motion' : 'Stop the motion';
}
label();
const watch = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) seen[isIntersecting ? 'add' : 'delete'](target);
  move();
}, { threshold: 0.25 });
[...films, nogames].forEach((place) => watch.observe(place));
document.addEventListener('visibilitychange', move);
calm.addEventListener('change', () => { still = calm.matches; label(); move(); });

// Geese has square pixels: each of his is a whole number of the screen's own.
function size() {
  const dots = devicePixelRatio || 1;
  const { width, height } = nogames.getBoundingClientRect();
  const pixel = Math.max(1, Math.round(Math.max(height * 11 / 800, width * 11 / 900) * dots)) / dots;
  geese.style.setProperty('--pixel', pixel);
  geese.style.left = `${Math.round(width * 0.438 * dots) / dots}px`;
  geese.style.top = `${Math.round(height * 0.075 * dots) / dots}px`;
}
new ResizeObserver(size).observe(nogames);
addEventListener('resize', size);

// The sending meter fills as the page moves past it.
const meter = $('.meter');
const percent = $('.percent');
const send = $('.send');
const hold = $('.hold');
let asked = false;
function scrolled() {
  asked = false;
  const tall = innerHeight;
  let part;
  if (hold.offsetHeight) {
    // Held in place: from when it has covered the last screen until it leaves.
    part = 1.3 - (hold.getBoundingClientRect().bottom - tall) / (hold.offsetHeight * 0.8);
  } else {
    const box = meter.getBoundingClientRect();
    part = (tall * 0.95 - box.top) / (tall * 0.5);
  }
  const at = Math.round(Math.min(1, Math.max(0, part)) * 100);
  if (meter.dataset.at !== String(at)) {
    meter.dataset.at = at;
    meter.style.setProperty('--at', at);
    percent.textContent = `${at}%`;
    meter.classList.toggle('over', at > 50);
    meter.classList.toggle('done', at === 100);
  }
  move();
}
addEventListener('scroll', () => { if (!asked) { asked = true; requestAnimationFrame(scrolled); } }, { passive: true });
addEventListener('resize', scrolled);
scrolled();

// Moving through the page with the keyboard never lands on something under another screen.
document.addEventListener('focusin', ({ target }) => {
  const panel = target.closest('.stack .panel');
  if (!panel || getComputedStyle(panel).position !== 'sticky' || !target.matches(':focus-visible')) return;
  const next = panel.nextElementSibling?.nextElementSibling;
  const under = next?.classList.contains('panel') && next.getBoundingClientRect().top < innerHeight - 2;
  if (under || panel.getBoundingClientRect().top > 2) (panel.previousElementSibling ?? document.body).scrollIntoView();
});

// Blocks unfold, and Geese walks in behind his words.
if (!still) {
  const arrive = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) continue;
      arrive.unobserve(target);
      if (target === nogames) {
        geese.classList.add('in');
        geese.classList.remove('away');
      } else {
        all('.unfold', target).forEach((block, n) => {
          block.style.setProperty('--late', `${n * 0.07}s`);
          block.classList.add('now');
        });
      }
    }
  }, { threshold: 0.2 });
  for (const group of all('.wall, .status')) {
    all('.fact', group).forEach((block) => block.classList.add('unfold'));
    arrive.observe(group);
  }
  geese.classList.add('away');
  arrive.observe(nogames);
}

// A command is copied with one press.
for (const copy of all('.line button')) {
  if (!navigator.clipboard) break;
  copy.hidden = false;
  copy.addEventListener('click', async () => {
    const done = await navigator.clipboard.writeText($('code', copy.parentElement).textContent).then(() => true, () => false);
    copy.textContent = done ? 'Copied' : 'Select it';
    setTimeout(() => { copy.textContent = 'Copy'; }, 1600);
  });
}

// The tour. PLAY slams across the screen, as it does in the app, and the film starts.
const tour = $('.tour');
const film = $('video', tour);
const lost = $('.lost', tour);

film.addEventListener('error', () => { film.hidden = true; lost.hidden = false; });
async function slam(from, to, time, easing) {
  const block = document.createElement('div');
  block.className = 'slam';
  document.body.append(block);
  const box = ({ x, y, width, height }) => ({ left: `${x}px`, top: `${y}px`, width: `${width}px`, height: `${height}px` });
  const across = { x: 0, y: from.y, width: innerWidth, height: from.height };
  await block.animate([box(from), box(across)], { duration: 130, easing: 'ease-out', fill: 'forwards' }).finished;
  await block.animate([box(across), box(to)], { duration: time, easing, fill: 'forwards' }).finished;
  return block;
}
for (const play of all('[data-tour]')) {
  play.href = media('tour.mp4');
  play.addEventListener('click', async (event) => {
    if (event.ctrlKey || event.metaKey || event.shiftKey || !tour.showModal) return;
    event.preventDefault();
    if (tour.open) return;
    // Set each time, so that a tour that did not load is asked for again.
    lost.hidden = true;
    film.hidden = false;
    film.poster = media('tour.webp');
    film.src = play.href;
    const block = still ? null : await slam(play.getBoundingClientRect(), { x: 0, y: 0, width: innerWidth, height: innerHeight }, 220, 'ease-in-out');
    tour.showModal();
    block?.remove();
    film.play().catch(() => {});
    move();
  });
}
$('.block', tour).addEventListener('click', () => tour.close());
film.addEventListener('ended', () => tour.close());
tour.addEventListener('close', () => { film.pause(); move(); });
