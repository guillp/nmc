---
title: "nmc — NexusMods, beautifully organized"
hide:
  - navigation
  - toc
  - path
---

<section class="nmc-hero">
  <div>
    <span class="nmc-eyebrow">Reproducible NexusMods modpacks</span>
    <h1>Your NexusMods mod manager,<br><span>your mods, your choices.</span></h1>
    <p class="nmc-hero__lead">
      Declare your mods, lock every file, and get reproducible extracts—
      without manual downloads or archive wrangling.
    </p>
    <div class="nmc-actions">
      <a class="nmc-button nmc-button--primary" href="getting-started/">
        Start building <span aria-hidden="true">→</span>
      </a>
      <a class="nmc-button nmc-button--ghost" href="commands/">Explore commands</a>
    </div>
    <div class="nmc-meta" aria-label="Product highlights">
      <span>Pure-Rust implementation, works on Windows, Linux and macOS</span>
      <span>Checksum verified downloads</span>
      <span>Distributable lock files</span>
    </div>
  </div>
  <div class="nmc-terminal" aria-label="Example nmc terminal session">
    <div class="nmc-terminal__bar">
      <span class="nmc-terminal__dots" aria-hidden="true"><i></i><i></i><i></i></span>
      <span>my-modpack — nmc</span>
      <span></span>
    </div>
    <pre><code><span class="nmc-term__prompt">$</span>nmc init --game baldursgate3
<span class="nmc-term__success">✓</span>Initialized nmc project `my-modpack` for game `baldursgate3`
<span class="nmc-term__prompt">$</span>nmc add https://www.nexusmods.com/games/baldursgate3/collections/anung9
<span class="nmc-term__success">✓</span>Added collection `anung9`
<span class="nmc-term__prompt">$</span>nmc add https://www.nexusmods.com/baldursgate3/mods/17089
<span class="nmc-term__success">✓</span>Added mod 17089 (Example Mod)
<span class="nmc-term__prompt">$</span>nmc lock
<span class="nmc-term__success">✓</span>Wrote nmc.lock
<span class="nmc-term__prompt">$</span>nmc extract
<span class="nmc-term__success">✓</span>Created mods and extracted archives</code></pre>
    <div class="nmc-terminal__status">
      <span>●</span> Lockfile current · ready to play
    </div>
  </div>
</section>

<div class="nmc-band">
  <section class="nmc-section">
    <div class="nmc-section__heading">
      <span class="nmc-eyebrow">Why nmc</span>
      <h2>From archive chaos to reproducible extracts</h2>
      <p>
        nmc brings package-manager discipline to NexusMods while keeping your
        modpack readable, repairable, and easy to share.
      </p>
    </div>
    <div class="nmc-card-grid">
      <article class="nmc-card">
        <span class="nmc-card__icon" aria-hidden="true">{ }</span>
        <h3>Declare once</h3>
        <p>
          Keep mods and collections in a small, human-editable manifest.
          Your choices stay visible instead of disappearing into a mod manager.
        </p>
      </article>
      <article class="nmc-card">
        <span class="nmc-card__icon" aria-hidden="true">✓</span>
        <h3>Resolve exactly</h3>
        <p>
          Pin file IDs, record BLAKE3 checksums, and detect file conflicts
          before anything touches your game directory.
        </p>
      </article>
      <article class="nmc-card">
        <span class="nmc-card__icon" aria-hidden="true">↻</span>
        <h3>Extract confidently</h3>
        <p>
          Stage every archive, preserve existing files by default, and reproduce
          the same verified extraction on every machine.
        </p>
      </article>
    </div>
  </section>
</div>

<section class="nmc-section">
  <div class="nmc-section__heading">
    <span class="nmc-eyebrow">One calm workflow</span>
    <h2>Declare. Resolve. Extract.</h2>
    <p>
      Five commands take you from an empty folder to a verified extraction.
      The generated lockfile lets you reproduce it on another machine.
    </p>
  </div>
  <ol class="nmc-steps">
    <li>
      <span class="nmc-steps__number">01 / INITIALIZE</span>
      <h3>Create a project</h3>
      <p>Choose your game and extraction target.</p>
    </li>
    <li>
      <span class="nmc-steps__number">02 / DECLARE</span>
      <h3>Add your mods</h3>
      <p>Use NexusMods URLs, numeric IDs, or collection slugs.</p>
    </li>
    <li>
      <span class="nmc-steps__number">03 / RESOLVE</span>
      <h3>Write the lock</h3>
      <p>Download archives and record checksums and conflicts.</p>
    </li>
    <li>
      <span class="nmc-steps__number">04 / EXTRACT</span>
      <h3>Build the target</h3>
      <p>Reproduce your target with verified inputs.</p>
    </li>
  </ol>
  <div class="nmc-code-card">
    <div class="nmc-code-card__label">nmc CLI</div>
    <pre><code class="language-sh">nmc init --game baldursgate3
nmc add https://www.nexusmods.com/games/baldursgate3/collections/anung9
nmc add https://www.nexusmods.com/baldursgate3/mods/17089
nmc lock
nmc extract</code></pre>
  </div>
</section>

<section class="nmc-cta">
  <div>
    <span class="nmc-eyebrow">Your next modpack starts here</span>
    <h2>Ready for reproducible extracts?</h2>
    <p>Install nmc and reproduce your modpack in minutes.</p>
  </div>
  <div class="nmc-actions">
    <a class="nmc-button nmc-button--primary" href="getting-started/">Get started</a>
    <a class="nmc-button nmc-button--ghost" href="https://github.com/guillp/nmc">
      View on GitHub
    </a>
  </div>
</section>
