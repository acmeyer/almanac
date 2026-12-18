// A stand-in backend with sample data, used when the window runs in a plain browser
// (`npm run dev`), for working on how it looks without the app or a model. Nothing here is
// real: answers are scripted.

import type {
  AttachmentKind,
  CatalogModel,
  AppInfo,
  Backend,
  CatalogPack,
  ChatSummary,
  ChatView,
  CommandLine,
  ContextReport,
  Decision,
  EngineStatus,
  Grant,
  LibraryView,
  ModelView,
  SettingsView,
  SourceDocument,
  UiEvent,
  VoiceCatalogModel,
  VoiceInfo,
  VoiceModel,
  VoiceSettings,
  VoiceUsing,
} from "./api";

const ROOT = "/Users/you/Almanac";

// The real catalog's packs, as of when this was written.
// models-catalog:start (from models/catalog.json)
const MODEL_CATALOG: (Omit<CatalogModel, "installed" | "fits" | "partial" | "downloading" | "vision_missing" | "photos"> & {
  file: string;
})[] = [
  {"id": "qwen4-35b-a3b", "name": "Qwen4 35B-A3B", "maker": "Qwen", "description": "The best all-round model in Almanac's evals, and quick: a mixture of experts, which uses only part of itself for each word it writes.", "license": "Apache-2.0", "page": "https://huggingface.co/lmstudio-community/Qwen4-35B-A3B-GGUF", "memory": 64, "evals": "73 of 74 eval answers passed; about 8 seconds per answer on an Apple M5 Pro.", "size": 36078191840, "file": "Qwen4-35B-A3B-Q4_K_M"},
  {"id": "qwen3.6-35b-a3b", "name": "Qwen3.6 35B-A3B", "maker": "Qwen", "description": "Nearly as accurate as Qwen4 35B-A3B in less memory, and the quickest model in the evals.", "license": "Apache-2.0", "page": "https://huggingface.co/lmstudio-community/Qwen3.6-35B-A3B-GGUF", "memory": 48, "evals": "72 of 74 eval answers passed; about 5 seconds per answer on an Apple M5 Pro.", "size": 21166757728, "file": "Qwen3.6-35B-A3B-Q4_K_M"},
  {"id": "inkling-2-mini", "name": "Inkling 2 Mini", "maker": "Thinking Machines", "description": "Passed every eval answer, in half the memory of Qwen4 35B-A3B. It writes more slowly.", "license": "Apache-2.0", "page": "https://huggingface.co/lmstudio-community/Inkling-2-Mini-GGUF", "memory": 32, "evals": "74 of 74 eval answers passed; about 28 seconds per answer on an Apple M5 Pro.", "size": 17478094048, "file": "Inkling-2-Mini-Q4_K_M"},
  {"id": "qwen3.8-27b", "name": "Qwen3.8 27B", "maker": "Qwen", "description": "Also passed every eval answer, in the same memory as Inkling 2 Mini, a little more slowly.", "license": "Apache-2.0", "page": "https://huggingface.co/lmstudio-community/Qwen3.8-27B-GGUF", "memory": 32, "evals": "74 of 74 eval answers passed; about 34 seconds per answer on an Apple M5 Pro.", "size": 16810714336, "file": "Qwen3.8-27B-Q4_K_M"},
  {"id": "qwen3.5-9b", "name": "Qwen3.5 9B", "maker": "Qwen", "description": "For computers with 16 GB of memory: small and quick, and nearly as accurate as the bigger models in the evals.", "license": "Apache-2.0", "page": "https://huggingface.co/lmstudio-community/Qwen3.5-9B-GGUF", "memory": 16, "evals": "72 of 74 eval answers passed; about 8 seconds per answer on an Apple M5 Pro.", "size": 5627044256, "file": "Qwen3.5-9B-Q4_K_M"},
];
// models-catalog:end

// voice-catalog:start (from models/catalog.json)
const VOICE_CATALOG: (Omit<VoiceCatalogModel, "installed" | "partial" | "downloading"> & { file: string })[] = [
  {"id": "qwen3-asr-0.6b", "name": "Qwen3 ASR 0.6B", "maker": "Qwen", "task": "listen", "description": "Small and quick, and nearly as accurate as Qwen3 ASR 1.7B. It hears 30 languages and tells which one you're speaking.", "languages": "30 languages and 22 Chinese dialects", "license": "Apache-2.0", "page": "https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF", "evals": "2.1% of words wrong in read speech, 0.9% in spoken questions; writes down a minute of speech in about a second on an Apple M5 Pro.", "size": 1019142080, "file": "Qwen3-ASR-0.6B-Q8_0"},
  {"id": "qwen3-asr-1.7b", "name": "Qwen3 ASR 1.7B", "maker": "Qwen", "task": "listen", "description": "The most accurate in Almanac's checks, at half the speed of Qwen3 ASR 0.6B and with a bigger download.", "languages": "30 languages and 22 Chinese dialects", "license": "Apache-2.0", "page": "https://huggingface.co/ggml-org/Qwen3-ASR-1.7B-GGUF", "evals": "1.8% of words wrong in read speech, 0.3% in spoken questions; writes down a minute of speech in about 2 seconds on an Apple M5 Pro.", "size": 2520744608, "file": "Qwen3-ASR-1.7B-Q8_0"},
  {"id": "kokoro-82m", "name": "Kokoro 82M", "maker": "hexgrad", "task": "speak", "description": "A natural-sounding voice that's small and quick: it reads a paragraph aloud in about a second. 28 voices, with American and British accents.", "languages": "English", "license": "Apache-2.0", "page": "https://huggingface.co/ggml-org/Kokoro-82M-GGUF", "evals": "Both listening models wrote down its speech with no words wrong; it reads 80 seconds aloud in 10 seconds on an Apple M5 Pro.", "size": 270230752, "file": "Kokoro-82M-F32"},
];
// voice-catalog:end

const KOKORO_VOICES = ["af_heart", "af_bella", "af_nicole", "af_sarah", "am_adam", "am_michael", "bf_emma", "bf_isabella", "bm_george", "bm_lewis"];

const CATALOG: Omit<CatalogPack, "installed" | "partial" | "downloading">[] = [
  {"slug": "survival", "name": "Survival", "description": "Emergency preparedness, first aid, water, food storage, cold and heat, and field manuals", "version": "2026-12", "license": "Mostly public domain (U.S. government); also CC BY-SA and some non-commercial guides", "noncommercial": true, "docs": 7746, "download": 44268231, "size": 74584064, "sources": ["Ready.gov", "U.S. government survival and first-aid manuals", "Emergency Response Guidebook 2024", "Nuclear War Survival Skills", "USDA Complete Guide to Home Canning", "IFRC first aid guidelines", "WHO Guidelines for Drinking-water Quality", "Stack Exchange: The Great Outdoors"]},
  {"slug": "medical", "name": "Medical", "description": "A medical encyclopedia, health topics and tests, how to take medicines, travel health, and military medicine manuals", "version": "2026-12", "license": "CC BY-SA 4.0 (WikiMed), public domain (U.S. government), Open Government Licence (NHS), and some non-commercial guides", "noncommercial": true, "docs": 83799, "download": 338018667, "size": 568082432, "sources": ["WikiMed", "MedlinePlus", "NHS Medicines A to Z", "CDC Travelers' Health", "Military medicine manuals", "WHO emergency and childbirth care"]},
  {"slug": "home-repair", "name": "Home, repair and off-grid", "description": "Repair guides for devices and appliances, home improvement, car repair, solar power, cookstoves and appropriate technology", "version": "2026-12", "license": "CC BY-SA (Appropedia, Energypedia, WikiCiv, Stack Exchange) and CC BY-NC-SA (iFixit, non-commercial)", "noncommercial": true, "docs": 500616, "download": 1537575315, "size": 3047088128, "sources": ["iFixit", "Stack Exchange: Home Improvement", "Stack Exchange: Motor Vehicle Maintenance and Repair", "Stack Exchange: Sustainable Living", "Stack Exchange: Amateur Radio", "Stack Exchange: Lifehacks", "Appropedia", "Energypedia", "WikiCiv", "Stack Exchange: Bicycles", "Stack Exchange: Woodworking", "Stack Exchange: Electrical Engineering"]},
  {"slug": "food", "name": "Food and homesteading", "description": "Cooking, recipes, preserving, gardening, homebrewing and animals", "version": "2026-12", "license": "CC BY-SA (Stack Exchange, Wikibooks), public domain (USDA, Public Domain Recipes)", "noncommercial": false, "docs": 67342, "download": 174001808, "size": 311435264, "sources": ["Stack Exchange: Seasoned Advice", "Stack Exchange: Gardening & Landscaping", "Stack Exchange: Homebrewing", "Stack Exchange: Pets", "Public Domain Recipes", "Wikibooks Cookbook", "USDA Complete Guide to Home Canning"]},
  {"slug": "law-money", "name": "Law and money", "description": "How law works in practice, consumers' rights, and personal finance: budgets, debt, taxes, saving and insurance", "version": "2026-12", "license": "CC BY-SA (Stack Exchange, Consumer Rights Wiki), public domain (U.S. government guides)", "noncommercial": false, "docs": 73852, "download": 258980769, "size": 451239936, "sources": ["Stack Exchange: Law", "Stack Exchange: Personal Finance & Money", "Consumer Rights Wiki", "U.S. government money guides"]},
  {"slug": "travel", "name": "Travel and languages", "description": "Travel guides and phrasebooks for places around the world, and Q&A on travel, living abroad and learning languages", "version": "2026-12", "license": "CC BY-SA (Wikivoyage, Stack Exchange)", "noncommercial": false, "docs": 210916, "download": 703875916, "size": 1262583808, "sources": ["Wikivoyage", "Stack Exchange: Travel", "Stack Exchange: Expatriates", "Stack Exchange: English Language Learners", "Stack Exchange: Language Learning"]},
  {"slug": "flying", "name": "Flying", "description": "How to fly a small airplane: the FAA's pilot handbooks, the AIM, weather, the rules for pilots, test standards and pilots' questions and answers", "version": "2026-12", "license": "Mostly public domain (U.S. government); also CC BY-SA", "noncommercial": false, "docs": 27543, "download": 108330840, "size": 186257408, "sources": ["FAA pilot handbooks and the AIM", "Balloon Flying Handbook", "FAA test standards", "FAA pilot safety brochures", "Federal Aviation Regulations", "Stack Exchange: Aviation"]},
  {"slug": "textbooks", "name": "Textbooks", "description": "Open textbooks: Wikibooks' books on every subject, and OpenStax's college and high school textbooks", "version": "2026-12", "license": "CC BY-SA (Wikibooks); CC BY or CC BY-NC-SA (OpenStax, by book)", "noncommercial": true, "docs": 98487, "download": 583045702, "size": 1061109760, "sources": ["Wikibooks", "OpenStax", "OpenStax (non-commercial)"]},
  {"slug": "textbooks-full", "name": "Textbooks (Full)", "description": "Open textbooks: Wikibooks, OpenStax, and the LibreTexts libraries in every subject from K-12 to university", "version": "2026-12", "license": "CC BY-SA (Wikibooks); CC BY or CC BY-NC-SA (OpenStax, by book); mostly CC BY-NC-SA (LibreTexts), with some CK-12 and unlicensed pages", "noncommercial": true, "docs": 340955, "download": 1815915782, "size": 3515297792, "sources": ["Wikibooks", "OpenStax", "OpenStax (non-commercial)", "LibreTexts Biology", "LibreTexts Business", "LibreTexts Chemistry", "LibreTexts Engineering", "LibreTexts Geosciences", "LibreTexts Humanities", "LibreTexts K-12 Education", "LibreTexts Mathematics", "LibreTexts Medicine", "LibreTexts Physics", "LibreTexts Social Sciences", "LibreTexts Statistics", "LibreTexts Workforce"]},
  {"slug": "developer-docs", "name": "Developer docs", "description": "Reference documentation for about 240 programming languages, libraries and tools, and Q&A on Linux, servers and computers", "version": "2026-12", "license": "Each reference keeps its project's license (most are open licenses such as MIT, Apache, CC BY or CC BY-SA); Stack Exchange posts are CC BY-SA", "noncommercial": false, "docs": 1695935, "download": 3935710958, "size": 7262646272, "sources": ["DevDocs: Angular", "DevDocs: Angular.js", "DevDocs: Ansible", "DevDocs: Apache HTTP Server", "DevDocs: Apache Pig", "DevDocs: Astro", "DevDocs: Async", "DevDocs: Axios", "DevDocs: Babel", "DevDocs: Backbone.js", "DevDocs: Bash", "DevDocs: Bazel", "DevDocs: Bluebird", "DevDocs: Bootstrap", "DevDocs: Bottle", "DevDocs: Bower", "DevDocs: Support Tables", "DevDocs: Bun", "DevDocs: C", "DevDocs: CakePHP", "DevDocs: Celery", "DevDocs: Chai", "DevDocs: Chef", "DevDocs: click", "DevDocs: Clojure", "DevDocs: CMake", "DevDocs: Codeception", "DevDocs: CodeceptJS", "DevDocs: CodeIgniter", "DevDocs: CoffeeScript", "DevDocs: ColdFusion", "DevDocs: Composer", "DevDocs: Cordova", "DevDocs: CouchDB", "DevDocs: C++", "DevDocs: Crystal", "DevDocs: CSS", "DevDocs: Cycle.js", "DevDocs: Cypress", "DevDocs: D3.js", "DevDocs: D", "DevDocs: Dart", "DevDocs: date-fns", "DevDocs: Deno", "DevDocs: Django REST Framework", "DevDocs: Django", "DevDocs: Docker", "DevDocs: Dojo", "DevDocs: Web APIs", "DevDocs: Drupal", "DevDocs: DuckDB", "DevDocs: Eigen3", "DevDocs: Electron", "DevDocs: Elisp", "DevDocs: Elixir", "DevDocs: Ember.js", "DevDocs: Enzyme", "DevDocs: Erlang", "DevDocs: es-toolkit", "DevDocs: esbuild", "DevDocs: ESLint", "DevDocs: Express", "DevDocs: Falcon", "DevDocs: FastAPI", "DevDocs: Fish", "DevDocs: Flask", "DevDocs: Flow", "DevDocs: Fluture", "DevDocs: GCC", "DevDocs: Git", "DevDocs: GnuCOBOL", "DevDocs: GNU Fortran", "DevDocs: GNU Make", "DevDocs: Go", "DevDocs: Godot", "DevDocs: Graphite", "DevDocs: Graphviz", "DevDocs: Groovy", "DevDocs: Grunt", "DevDocs: GTK", "DevDocs: Hammerspoon", "DevDocs: Handlebars.js", "DevDocs: Hapi", "DevDocs: HAProxy", "DevDocs: Haskell", "DevDocs: Haxe", "DevDocs: Homebrew", "DevDocs: HTML", "DevDocs: htmx", "DevDocs: HTTP", "DevDocs: i3", "DevDocs: Immutable.js", "DevDocs: InfluxData", "DevDocs: Jasmine", "DevDocs: JavaScript", "DevDocs: Jekyll", "DevDocs: Jest", "DevDocs: Jinja", "DevDocs: Joi", "DevDocs: jq", "DevDocs: jQuery", "DevDocs: jQuery Mobile", "DevDocs: jQuery UI", "DevDocs: JSDoc", "DevDocs: Julia", "DevDocs: Knockout.js", "DevDocs: Koa", "DevDocs: Kotlin", "DevDocs: Kubectl", "DevDocs: Kubernetes", "DevDocs: Laravel", "DevDocs: LaTeX", "DevDocs: Leaflet", "DevDocs: Less", "DevDocs: Liquid", "DevDocs: Lit", "DevDocs: lodash", "DevDocs: LÖVE", "DevDocs: Lua", "DevDocs: Linux man pages", "DevDocs: MariaDB", "DevDocs: Marionette.js", "DevDocs: Markdown", "DevDocs: Matplotlib", "DevDocs: Meteor", "DevDocs: Ruby / Minitest", "DevDocs: Mocha", "DevDocs: Modernizr", "DevDocs: Moment.js Timezone", "DevDocs: Moment.js", "DevDocs: Mongoose", "DevDocs: Next.js", "DevDocs: nginx / Lua Module", "DevDocs: nginx", "DevDocs: Nim", "DevDocs: Nix", "DevDocs: Node.js", "DevDocs: Nokogiri", "DevDocs: npm", "DevDocs: NumPy", "DevDocs: Nushell", "DevDocs: OCaml", "DevDocs: Octave", "DevDocs: Odin", "DevDocs: OpenGL", "DevDocs: OpenJDK", "DevDocs: OpenLayers", "DevDocs: OpenTofu", "DevDocs: OpenTSDB", "DevDocs: Padrino", "DevDocs: pandas", "DevDocs: Perl", "DevDocs: Phalcon", "DevDocs: Phaser", "DevDocs: Phoenix", "DevDocs: PHP", "DevDocs: PHPUnit", "DevDocs: Playwright", "DevDocs: PointCloudLibrary", "DevDocs: Polars", "DevDocs: Pony", "DevDocs: PostgreSQL", "DevDocs: PowerShell", "DevDocs: Prettier", "DevDocs: Pug", "DevDocs: Puppeteer", "DevDocs: Pygame", "DevDocs: pytest", "DevDocs: Python", "DevDocs: PyTorch", "DevDocs: Q", "DevDocs: Qt", "DevDocs: QUnit", "DevDocs: R", "DevDocs: RabbitMQ", "DevDocs: Ruby / Rack", "DevDocs: Ruby on Rails", "DevDocs: Ramda", "DevDocs: React Bootstrap", "DevDocs: React Native", "DevDocs: React Router", "DevDocs: React", "DevDocs: ReactiveX", "DevDocs: Redis", "DevDocs: Redux", "DevDocs: Relay", "DevDocs: Requests", "DevDocs: RequireJS", "DevDocs: RethinkDB", "DevDocs: Ruby", "DevDocs: Rust", "DevDocs: RxJS", "DevDocs: SaltStack", "DevDocs: Sanctuary Def", "DevDocs: Sanctuary Type Classes", "DevDocs: Sanctuary", "DevDocs: Sass", "DevDocs: Scala", "DevDocs: scikit-image", "DevDocs: scikit-learn", "DevDocs: Sequelize", "DevDocs: Sinon.JS", "DevDocs: Socket.IO", "DevDocs: Spring Boot", "DevDocs: SQLite", "DevDocs: Statsmodels", "DevDocs: Svelte", "DevDocs: SVG", "DevDocs: Symfony", "DevDocs: Tcl/Tk", "DevDocs: Tcllib", "DevDocs: TensorFlow C++", "DevDocs: TensorFlow", "DevDocs: Terraform", "DevDocs: Three.js", "DevDocs: Tokio", "DevDocs: Trio", "DevDocs: Twig", "DevDocs: TypeScript", "DevDocs: Underscore.js", "DevDocs: Vagrant", "DevDocs: Valibot", "DevDocs: Varnish", "DevDocs: Vert.x", "DevDocs: Vite", "DevDocs: Vitest", "DevDocs: Vue Router", "DevDocs: Vue", "DevDocs: VueUse", "DevDocs: Vuex", "DevDocs: Vulkan", "DevDocs: Wagtail", "DevDocs: Web Extensions", "DevDocs: webpack", "DevDocs: Werkzeug", "DevDocs: WordPress", "DevDocs: XSLT & XPath", "DevDocs: Yarn", "DevDocs: Yii", "DevDocs: Zig", "DevDocs: Zsh", "Stack Exchange: Unix & Linux", "Stack Exchange: Ask Ubuntu", "Stack Exchange: Server Fault", "Stack Exchange: Super User"]},
  {"slug": "dictionary", "name": "Dictionary", "description": "Wiktionary: definitions, pronunciations, etymologies and translations for words in many languages", "version": "2026-12", "license": "CC BY-SA 4.0, Wiktionary contributors", "noncommercial": false, "docs": 10478495, "download": 3798612448, "size": 8838983680, "sources": ["Wiktionary"]},
  {"slug": "wikipedia-lite", "name": "Wikipedia (Lite)", "description": "The most-read English Wikipedia articles, text only", "version": "2026-12", "license": "CC BY-SA 4.0, Wikipedia contributors", "noncommercial": false, "docs": 74546, "download": 1194465921, "size": 1873244160, "sources": ["Wikipedia"]},
  {"slug": "wikipedia", "name": "Wikipedia", "description": "About a million of the most-read English Wikipedia articles, text only", "version": "2026-12", "license": "CC BY-SA 4.0, Wikipedia contributors", "noncommercial": false, "docs": 1157235, "download": 8697278401, "size": 14007660544, "sources": ["Wikipedia"]},
  {"slug": "wikipedia-full", "name": "Wikipedia (Full)", "description": "Every English Wikipedia article, text only", "version": "2026-12", "license": "CC BY-SA 4.0, Wikipedia contributors", "noncommercial": false, "docs": 7478421, "download": 23987974512, "size": 39767506944, "sources": ["Wikipedia"]},
];

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

const WATER_ANSWER = `For **clear water**, use regular unscented household bleach:

| Bleach strength | Drops per gallon |
|---|---|
| 6% | 8 drops |
| 8.25% | 6 drops |

1. Stir the water and let it stand for **30 minutes**.
2. It should have a slight chlorine smell. If it doesn't, repeat the dose and wait another 15 minutes.

If the water is cloudy, filter it through a clean cloth first, or double the dose.

Sources: Prep docs (Making water safe to drink › Disinfecting with bleach)`;

const WATER_SOURCE = {
  id: "prep-docs:12",
  title: "Making water safe to drink",
  library: "Prep docs",
  location: "/Users/you/Documents/Prep/water.pdf",
  marks: ["prep-docs:12", "prep-docs:13"],
  matched: true,
};

const WATER_DOCUMENT: SourceDocument = {
  id: "prep-docs:12",
  library: "Prep docs",
  pack: false,
  title: "Making water safe to drink",
  url: null,
  file: "/Users/you/Documents/Prep/water.pdf",
  source: null,
  license: null,
  page: 3,
  passages: [
    { id: "prep-docs:10", heading: "Making water safe to drink", text: "After a storm or flood, tap water may not be safe to drink. Use bottled water if you have it. If you don't, boil the water, or disinfect it with bleach." },
    { id: "prep-docs:11", heading: "Boiling", text: "Bring clear water to a rolling boil for **one minute** (three minutes above 6,500 feet). Let it cool, then store it in clean containers with covers." },
    { id: "prep-docs:12", heading: "Disinfecting with bleach", text: "Use regular, unscented chlorine bleach. Check the label for its strength.\n\n| Bleach strength | Drops per gallon |\n|---|---|\n| 6% | 8 drops |\n| 8.25% | 6 drops |\n\nStir the water and let it stand for **30 minutes**. It should have a slight chlorine smell. If it doesn't, repeat the dose and let it stand another 15 minutes." },
    { id: "prep-docs:13", heading: "Disinfecting with bleach", text: "If the water is cloudy, let it settle, then filter it through a clean cloth, paper towel or coffee filter. Use twice as much bleach for cloudy water." },
    { id: "prep-docs:14", heading: "Storing water", text: "Store at least one gallon per person per day for at least three days. Replace stored water every six months." },
  ],
  more_before: false,
  more_after: false,
};

const SUMMARY = `- **Goal:** keep drinking water safe through a week-long power outage, for a family of four.
- **Answers given:** 8 drops of 6% bleach per gallon (6 drops of 8.25%), then 30 minutes standing; or boil for 1 minute.
- **Documents used:** Making water safe to drink (Prep docs).
- **Still open:** how much water to store.`;

function sampleChat(): ChatView {
  return {
    id: "2026-12-12-091500-a1b2",
    title: "Disinfecting water with bleach",
    workdir: null,
    grants: [],
    mode: "ask",
    model: "Qwen4-35B-A3B-Q4_K_M",
    running: false,
    context_used: 4310,
    items: [
      { type: "user", text: "How much bleach do I add to a gallon of water to make it safe to drink?" },
      { type: "reasoning", text: "They want the dose for disinfecting water. I should search the prep docs for bleach doses." },
      { type: "tool", id: "c1", name: "search_library", summary: 'Searching for "bleach drops per gallon water"', ok: true, result: "2 results: Making water safe to drink; family-plan", change: null },
      { type: "tool", id: "c2", name: "read_passage", summary: "Reading prep-docs:12", ok: true, result: "Making water safe to drink (Prep docs)", change: null },
      { type: "text", text: WATER_ANSWER, sources: [WATER_SOURCE] },
    ],
  };
}

/** A photo for the preview: a fern by a creek, drawn. */
async function samplePhoto(): Promise<ArrayBuffer> {
  const c = document.createElement("canvas");
  c.width = 640;
  c.height = 480;
  const g = c.getContext("2d")!;
  const sky = g.createLinearGradient(0, 0, 0, 480);
  sky.addColorStop(0, "#9cc7e8");
  sky.addColorStop(0.55, "#d9ead3");
  sky.addColorStop(0.56, "#6b8f5a");
  sky.addColorStop(1, "#3f5f36");
  g.fillStyle = sky;
  g.fillRect(0, 0, 640, 480);
  g.fillStyle = "#7fa7c9";
  g.fillRect(0, 330, 640, 60);
  g.strokeStyle = "#2f6b2a";
  g.lineWidth = 4;
  g.beginPath();
  g.moveTo(320, 470);
  g.quadraticCurveTo(300, 260, 380, 90);
  g.stroke();
  g.fillStyle = "#3d8b37";
  for (let i = 0; i < 16; i++) {
    const t = i / 16;
    const x = 320 - 20 * t + 60 * t * t;
    const y = 460 - 360 * t;
    const len = 110 * (1 - t) + 20;
    for (const side of [-1, 1]) {
      g.beginPath();
      g.ellipse(x + side * len * 0.5, y, len * 0.5, 9, side * -0.35, 0, Math.PI * 2);
      g.fill();
    }
  }
  const blob = await new Promise<Blob>((done) => c.toBlob((b) => done(b!), "image/png"));
  return blob.arrayBuffer();
}

function kindOf(name: string): AttachmentKind {
  if (/\.(jpe?g|png|gif|bmp)$/i.test(name)) return "image";
  if (/\.(pdf|docx|epub|html?)$/i.test(name)) return "document";
  return "text";
}

function photoChat(): ChatView {
  return {
    id: "2026-12-14-160000-f0e1",
    title: "Is the creek water safe?",
    workdir: null,
    grants: [],
    mode: "ask",
    model: "Qwen4-35B-A3B-Q4_K_M",
    running: false,
    context_used: 6120,
    items: [
      {
        type: "user",
        text: "Is this safe to drink from? It's the creek behind the house. The county's test results are attached.",
        attachments: [
          { name: "IMG_2041.jpg", kind: "image", bytes: 412_380 },
          { name: "Creek water test 2026.pdf", kind: "document", bytes: 88_210 },
        ],
      },
      {
        type: "text",
        text: "Not without treating it first. The photo shows clear, moving water, but that doesn't rule out germs, and the county's test found **E. coli** above the limit for drinking in two of four samples.\n\nBoil it for one minute, or filter it and then add 8 drops of 6% bleach per gallon.",
      },
    ],
  };
}

export function mockBackend(): Backend {
  // `?fresh` starts as on a new computer: no model yet, so the welcome screen shows.
  const params = new URLSearchParams(location.search);
  const fresh = params.has("fresh");
  const windows = params.has("windows");
  const project = windows ? "C:\\Users\\you\\projects\\prep" : "/Users/you/projects/prep";
  const script = project + (windows ? "\\doses.py" : "/doses.py");
  const command = windows ? "python doses.py" : "python3 doses.py";
  // `?blind`: the model in use can't see photos (downloaded before its vision projector was).
  const blind = params.has("blind");
  // `?cli=other`: another almanac command is on the PATH; `?cli=none`: this copy has none.
  const cliParam = params.get("cli");
  let commandLine: CommandLine | null =
    cliParam === "none"
      ? null
      : {
          installed: null,
          install: windows ? "Adds Almanac's folder to your PATH." : "Adds it to /usr/local/bin. macOS may ask for your password.",
          other: cliParam === "other" ? "/Users/you/.local/bin/almanac" : null,
        };
  let engine: EngineStatus = {
    state: fresh ? "none" : "loading",
    model: fresh ? null : "Qwen4-35B-A3B-Q4_K_M",
    model_bytes: 36.1e9,
    error: null,
    tools: true,
    vision: !blind,
    vision_failed: false,
    context: 32768,
    log_path: `${ROOT}/.almanac/logs/engine.log`,
  };
  const engineListeners: ((s: EngineStatus) => void)[] = [];
  const load = (model: string) => {
    engine = { ...engine, state: "loading", model };
    engineListeners.forEach((l) => l(engine));
    setTimeout(() => {
      engine = { ...engine, state: "ready" };
      engineListeners.forEach((l) => l(engine));
    }, 1500);
  };
  if (!fresh) load("Qwen4-35B-A3B-Q4_K_M");

  const chats = new Map<string, ChatView>();
  const first = sampleChat();
  chats.set(first.id, first);
  const photos = photoChat();
  chats.set(photos.id, photos);
  // Staged attachments, and those kept with chats, by "<chat>/<name>".
  const staged = new Map<string, { name: string; bytes: Uint8Array }>();
  const kept = new Map<string, Uint8Array>();
  let stagedCount = 0;
  const stage = (name: string, bytes: Uint8Array) => {
    const id = `${++stagedCount}`.padStart(16, "0");
    staged.set(id, { name, bytes });
    return { id, name, kind: kindOf(name), bytes: bytes.length };
  };
  // A new computer has no chats yet.
  const summaries: ChatSummary[] = fresh
    ? []
    : [
        { id: photos.id, title: photos.title, created: "", workdir: null },
        { id: first.id, title: first.title, created: "", workdir: null },
        { id: "2026-12-11-180000-c3d4", title: "Generator safety checklist", created: "", workdir: null },
        { id: "2026-12-09-120000-e5f6", title: "Dose table script", created: "", workdir: "/Users/you/projects/prep" },
        { id: "2026-11-02-120000-0708", title: "Planning the family meeting point", created: "", workdir: null },
      ];
  let settings: SettingsView = {
    model: "Qwen4-35B-A3B-Q4_K_M",
    models_dir: `${ROOT}/models`,
    mode: "ask",
    reasoning: "medium",
    context: 32768,
    condense: true,
    command_timeout: 120,
    theme: "system",
    check_for_updates: false,
    notify: true,
    settings_path: `${ROOT}/settings.toml`,
  };
  let grants: Grant[] = [{ path: "/Users/you/Documents/Manuals", write: false, network: false }];
  let memory = "Lives in Vermont; well water.\nHas a 6% bleach jug and a 7 kW generator.\n";
  const models: ModelView[] = fresh
    ? []
    : [
        {
          name: "Qwen4-35B-A3B-Q4_K_M",
          path: `${ROOT}/models/qwen4-35b-a3b/Qwen4-35B-A3B-Q4_K_M.gguf`,
          bytes: 36.1e9,
          vision: !blind,
          linked: false,
          add_vision: blind ? ["qwen4-35b-a3b", 902_821_984] : null,
        },
        { name: "Gemma-5-12B-it-Q4_K_M", path: `${ROOT}/models/Gemma-5-12B-it-Q4_K_M.gguf`, bytes: 7.3e9, vision: false, linked: false, add_vision: null },
      ];
  const libraries: LibraryView[] = [
    { slug: "prep-docs", name: "Prep docs", description: "Our family's emergency plans and guides", kind: "files", docs: 3, folders: ["/Users/you/Documents/Prep"], files_dir: `${ROOT}/libraries/prep-docs/files`, files: [] },
    { slug: "survival", name: "Survival", description: CATALOG[0].description, kind: "pack", docs: CATALOG[0].docs, folders: [], files_dir: null, files: [] },
    { slug: "medical", name: "Medical", description: CATALOG[1].description, kind: "pack", docs: CATALOG[1].docs, folders: [], files_dir: null, files: [] },
    {
      slug: "workspace",
      name: "Almanac's notes and artifacts",
      description: "Notes and files Almanac wrote in earlier chats",
      kind: "workspace",
      docs: 3,
      folders: [],
      files_dir: null,
      files: [
        { path: `${ROOT}/artifacts/vegetable-preservation-guide.md`, name: "vegetable-preservation-guide.md", modified: Date.now() / 1000 - 600, bytes: 9191 },
        { path: `${ROOT}/artifacts/backpacking-packing-list.md`, name: "backpacking-packing-list.md", modified: Date.now() / 1000 - 7200, bytes: 3172 },
        { path: `${ROOT}/notes/generator-maintenance.md`, name: "generator-maintenance.md", modified: Date.now() / 1000 - 86400 * 3, bytes: 1840 },
      ],
    },
  ];
  // The computer the sample data is on.
  const MEMORY = 32;
  const modelCatalog = MODEL_CATALOG.map((m) => ({ ...m, fits: m.memory <= MEMORY, partial: 0, downloading: false }));
  // `?voice=none`: nothing can write down speech yet; `?voice=apple`: Apple's needs its model;
  // `?voice=models`: speech models downloaded.
  const voiceParam = params.get("voice");
  let apple: VoiceInfo["apple"] = windows
    ? null
    : { available: true, locale: "en-US", status: voiceParam === "apple" ? "supported" : "installed", reason: null };
  if (voiceParam === "none") apple = windows ? null : { available: false, locale: null, status: null, reason: "Needs macOS 26 or later." };
  const voiceCatalog = VOICE_CATALOG.map((m) => ({ ...m }));
  let voiceModels: VoiceModel[] =
    voiceParam === "models"
      ? voiceCatalog
          .filter((m) => m.id !== "qwen3-asr-1.7b")
          .map((m) => ({ name: m.file, task: m.task, bytes: m.size, path: `${ROOT}/voice/${m.id}/${m.file}.gguf` }))
      : [];
  let voicePrefs: VoiceSettings = { listen: "", speak: "", voice: "", speed: 1, read_aloud: false, language: "" };
  const voiceInfo = (): VoiceInfo => {
    const listens = voiceModels.filter((m) => m.task === "listen");
    const speaks = voiceModels.filter((m) => m.task === "speak");
    const appleReady = !!apple?.available && apple.status === "installed";
    const named = (n: string, list: VoiceModel[]): VoiceUsing => (list.some((m) => m.name === n) ? { kind: "model", name: n } : { kind: "none" });
    const listen: VoiceUsing =
      voicePrefs.listen === "apple"
        ? appleReady ? { kind: "apple", locale: apple!.locale! } : { kind: "none" }
        : voicePrefs.listen
          ? named(voicePrefs.listen, listens)
          : appleReady
            ? { kind: "apple", locale: apple!.locale! }
            : listens[0] ? { kind: "model", name: listens[0].name } : { kind: "none" };
    const speak: VoiceUsing =
      voicePrefs.speak === "system"
        ? { kind: "system" }
        : voicePrefs.speak
          ? named(voicePrefs.speak, speaks)
          : speaks[0] ? { kind: "model", name: speaks[0].name } : { kind: "system" };
    return {
      listen,
      speak,
      apple,
      settings: { ...voicePrefs },
      models: voiceModels.map((m) => ({ ...m })),
      catalog: voiceCatalog.map((m) => ({
        ...m,
        installed: voiceModels.find((x) => x.name === m.file)?.name ?? null,
        partial: 0,
        downloading: false,
      })),
      folder: `${ROOT}/voice`,
    };
  };

  const catalog: CatalogPack[] = CATALOG.map((p) => ({
    ...p,
    installed: libraries.some((l) => l.slug === p.slug) ? p.version : null,
    partial: p.slug === "wikipedia" ? 3.1e9 : 0,
    downloading: false,
  }));
  const approvals = new Map<number, (d: Decision) => void>();
  let nextApproval = 1;

  async function stream(on: (e: UiEvent) => void, text: string, chunk = 6) {
    for (let i = 0; i < text.length; i += chunk) {
      on({ type: "text", text: text.slice(i, i + chunk) });
      await sleep(12);
    }
  }

  const appInfo = async (): Promise<AppInfo> => ({
    version: "0.1.0",
    platform: windows ? "windows" : "macos",
    root: windows ? "C:\\Users\\you\\Almanac" : ROOT,
    error: null,
    sandbox: windows ? "none" : "seatbelt",
    engine,
  });

  return {
    appInfo,
    reload: appInfo,
    onEngine: async (cb) => {
      engineListeners.push(cb);
      return () => {};
    },
    engineRestart: async () => {},

    modelsList: async () => models,
    modelAdd: async (path) => {
      const m = { name: path.split("/").pop()!.replace(/\.gguf$/, ""), path, bytes: 4e9, vision: false, linked: true, add_vision: null };
      models.push(m);
      return m;
    },
    modelUse: async (name) => {
      engine = { ...engine, model: name };
      engineListeners.forEach((l) => l(engine));
    },

    settingsGet: async () => settings,
    settingsSet: async (key, value) => {
      settings = { ...settings, [key]: value };
      return settings;
    },
    grantsList: async () => grants,
    grantSet: async (path, write, network) => {
      grants = [...grants.filter((g) => g.path !== path), { path, write, network }];
      return grants;
    },
    grantRemove: async (path) => {
      grants = grants.filter((g) => g.path !== path);
      return grants;
    },
    memoryGet: async () => memory,
    memorySet: async (text) => {
      memory = text;
    },
    undoChange: async () => "/Users/you/projects/prep/doses.py",

    librariesList: async () => libraries,
    libraryCreate: async (name, description, folders) => {
      const slug = name.toLowerCase().replace(/\W+/g, "-");
      libraries.unshift({ slug, name, description, kind: "files", docs: 0, folders, files_dir: null, files: [] });
      return slug;
    },
    libraryAddFolder: async () => {},
    libraryImport: async (_slug, files) => files.length,
    librarySync: async (slug, onProgress) => {
      for (let i = 1; i <= 5; i++) {
        onProgress({ type: "reading", path: `/Users/you/Documents/Prep/guide-${i}.pdf`, done: i });
        await sleep(300);
      }
      const lib = libraries.find((l) => l.slug === slug);
      if (lib) lib.docs += 5;
      return { added: 5, updated: 0, removed: 0, unchanged: 3, failed: [] };
    },
    libraryRemove: async (slug) => {
      const i = libraries.findIndex((l) => l.slug === slug);
      if (i >= 0) libraries.splice(i, 1);
      const c = catalog.find((p) => p.slug === slug);
      if (c) c.installed = null;
    },

    packsCatalog: async () => catalog.map((p) => ({ ...p })),
    packDownload: async (slug, onProgress) => {
      const p = catalog.find((c) => c.slug === slug)!;
      for (let done = p.partial; done < p.download; done += p.download / 40) {
        onProgress({ type: "downloading", done, total: p.download });
        await sleep(100);
      }
      for (let i = 0; i <= 10; i++) {
        onProgress({ type: "unpacking", done: i, total: 10 });
        await sleep(80);
      }
      p.installed = p.version;
      p.partial = 0;
      libraries.splice(libraries.length - 1, 0, { slug, name: p.name, description: p.description, kind: "pack", docs: p.docs, folders: [], files_dir: null, files: [] });
      return p.name;
    },
    packCancel: async () => {},

    modelsCatalog: async () => ({
      memory: MEMORY,
      suggested: modelCatalog.find((m) => m.fits)?.id ?? null,
      models: modelCatalog.map((m) => {
        const installed = models.find((f) => f.name.toLowerCase() === m.file.toLowerCase())?.name ?? null;
        // Every model in the catalog has a vision projector.
        return { ...m, photos: true, installed, vision_missing: installed && !engine.vision ? 902_821_984 : null };
      }),
    }),
    modelDownload: async (id, onProgress) => {
      const m = modelCatalog.find((c) => c.id === id)!;
      for (let done = m.partial; done < m.size; done += m.size / 40) {
        onProgress({ type: "downloading", done, total: m.size });
        await sleep(100);
      }
      onProgress({ type: "checking", done: m.size, total: m.size });
      await sleep(600);
      m.partial = 0;
      const name = m.file;
      const hadOne = engine.state !== "none";
      const had = models.find((f) => f.name === name);
      if (had) Object.assign(had, { vision: true, add_vision: null });
      else models.push({ name, path: `${ROOT}/models/${id}/${name}.gguf`, bytes: m.size, vision: true, linked: false, add_vision: null });
      if (!hadOne || engine.model === name) {
        engine = { ...engine, vision: true };
        load(name);
      }
      return name;
    },
    modelCancel: async () => {},
    packInstallFile: async () => {
      throw new Error("Installing from a file works in the app.");
    },

    updateCheck: async () => {
      await sleep(600);
      return { version: "0.2.0", current: "0.1.0", notes: "Faster library search, and packs download in the app.", date: null };
    },
    updateInstall: async (onProgress) => {
      const total = 31e6;
      for (let done = 0; done <= total; done += total / 30) {
        onProgress({ type: "downloading", done, total });
        await sleep(60);
      }
      onProgress({ type: "installing" });
      await sleep(500);
    },
    appRestart: async () => {
      location.reload();
    },
    voiceInfo: async () => voiceInfo(),
    voicePrepare: async () => {},
    voiceTranscribe: async () => {
      await sleep(500);
      return "What should go in a first aid kit for a week of camping?";
    },
    voiceSpeak: async () => {
      throw new Error("Speech models read aloud in the app.");
    },
    voiceVoices: async () => KOKORO_VOICES,
    voiceSet: async (key, value) => {
      voicePrefs = { ...voicePrefs, [key]: value };
      if (key === "speak") voicePrefs.voice = "";
      return voiceInfo();
    },
    voiceAppleInstall: async (onProgress) => {
      for (let f = 0; f <= 1; f += 0.1) {
        onProgress(f);
        await sleep(150);
      }
      apple = { ...apple!, status: "installed" };
      return voiceInfo();
    },
    voiceDownload: async (id, onProgress) => {
      const m = voiceCatalog.find((c) => c.id === id)!;
      for (let done = 0; done < m.size; done += m.size / 30) {
        onProgress({ type: "downloading", done, total: m.size });
        await sleep(80);
      }
      onProgress({ type: "checking", done: m.size, total: m.size });
      await sleep(400);
      voiceModels.push({ name: m.file, task: m.task, bytes: m.size, path: `${ROOT}/voice/${id}/${m.file}.gguf` });
      return m.file;
    },
    voiceCancel: async () => {},
    voiceAdd: async () => {
      throw new Error("Adding a speech model works in the app.");
    },
    voiceRemove: async (name) => {
      voiceModels = voiceModels.filter((m) => m.name !== name);
      return voiceInfo();
    },
    voiceStop: async () => {},

    commandLine: async () => commandLine,
    commandLineInstall: async () => {
      await sleep(700);
      const installed = windows ? "C:\\Users\\you\\AppData\\Local\\Almanac\\almanac.exe" : "/usr/local/bin/almanac";
      commandLine = commandLine && { ...commandLine, installed };
      return commandLine;
    },

    chatsList: async () => summaries,
    chatValidateWorkdir: async () => {},
    chatCreate: async (workdir, mode) => {
      const id = `2026-12-12-${String(Date.now()).slice(-6)}-ffff`;
      const v: ChatView = { id, title: "", workdir, grants: [], mode, model: engine.model ?? "", items: [], running: false, context_used: 0 };
      chats.set(id, v);
      return v;
    },
    chatOpen: async (id) => chats.get(id) ?? { ...sampleChat(), id, title: summaries.find((s) => s.id === id)?.title ?? "" },
    chatContext: async (id): Promise<ContextReport> => {
      await sleep(120);
      const v = chats.get(id) ?? sampleChat();
      const condensed = v.items.some((i) => i.type === "condensed");
      const used = v.context_used || 4310;
      const split: [ContextReport["parts"][number]["part"], number][] = condensed
        ? [["instructions", 1850], ["summary", 170], ["you", 60], ["answers", 20]]
        : [["instructions", 1850], ["you", 120], ["answers", 980], ["results", 1360]];
      const sum = split.reduce((a, [, t]) => a + t, 0);
      return {
        context: 32768,
        used,
        measured: true,
        parts: split.map(([part, t]) => ({ part, tokens: Math.round((t * used) / sum) })),
        summary: condensed ? SUMMARY : null,
        condense: settings.condense,
        condense_at: 22937,
        can_condense: !condensed,
      };
    },
    chatCondense: async (id) => {
      await sleep(1500);
      const base = chats.get(id) ?? { ...sampleChat(), id };
      const v: ChatView = {
        ...base,
        items: [
          { type: "user", text: "Our power may be out for a week. What should I do about drinking water?" },
          { type: "text", text: "Store at least a gallon per person per day, and have a way to make water safe: boiling, or bleach." },
          { type: "condensed", summary: SUMMARY },
          ...base.items.filter((i) => i.type !== "condensed"),
        ],
        context_used: 2100,
      };
      chats.set(id, v);
      return v;
    },
    chatDelete: async () => {},
    chatRename: async () => {},
    chatExportName: async (id) => {
      const title = chats.get(id)?.title || summaries.find((s) => s.id === id)?.title || "";
      return `${title.replace(/[\\/:*?"<>|]+/g, "-").trim() || "Untitled chat"}.md`;
    },
    chatExport: async () => {
      await sleep(300);
    },
    chatsExportAll: async (dir) => {
      await sleep(800);
      return `${dir}${windows ? "\\" : "/"}Almanac chats 2026-12-18`;
    },
    chatSetMode: async () => {},
    chatSetWorkdir: async (id, workdir) => ({ ...(chats.get(id) ?? sampleChat()), workdir }),
    stopTurn: async () => {},
    answerApproval: async (id, decision) => {
      approvals.get(id)?.(decision);
      approvals.delete(id);
    },
    attachmentStage: async (name, bytes) => {
      await sleep(250);
      return stage(name, bytes);
    },
    attachmentStageFile: async (path) => {
      await sleep(500);
      const name = path.split(/[\\/]/).pop()!;
      if (/\.(zip|app|dmg)$/i.test(name)) {
        throw new Error(`Almanac can't read ${name}. It can read photos, text files, PDFs, Word documents, EPUB books and web pages.`);
      }
      return stage(name, new Uint8Array(48_213));
    },
    attachmentUnstage: async (id) => {
      staged.delete(id);
    },
    attachmentReadPhoto: async () => samplePhoto(),
    attachmentBytes: async (chat, name) => {
      const bytes = kept.get(`${chat}/${name}`);
      return bytes ? (bytes.buffer as ArrayBuffer) : samplePhoto();
    },
    attachmentOpen: async () => {},
    onFileDrag: async () => () => {},
    sendMessage: async (id, text, attachments, on) => {
      for (const s of attachments) {
        const f = staged.get(s);
        if (f) kept.set(`${id}/${f.name}`, f.bytes);
        staged.delete(s);
      }
      await sleep(300);
      for (const piece of ["The person ", "is asking ", "something; ", "let me check ", "the libraries first."]) {
        on({ type: "reasoning", text: piece });
        await sleep(120);
      }
      const wantsFile = /script|file|write|save/i.test(text);
      const wantsList = /list/i.test(text);
      if (wantsList) {
        // Almanac's own artifacts folder: written without asking in this sample.
        const list = `${ROOT}/artifacts/packing-list.md`;
        on({ type: "tool_start", id: "w2", name: "write_file", summary: "Writing packing-list.md" });
        await sleep(300);
        on({ type: "tool_end", id: "w2", name: "write_file", ok: true, summary: "Created ~/Almanac/artifacts/packing-list.md (24 lines)", change: 8, file: list });
        await stream(on, "I saved a packing list for three days on the trail: shelter, water, food, clothing and first aid, with weights.\n\nSources: none (from my own knowledge)");
      } else if (wantsFile) {
        on({ type: "tool_start", id: "w1", name: "write_file", summary: "Writing doses.py" });
        const id = nextApproval++;
        const decision = new Promise<Decision>((r) => approvals.set(id, r));
        on({
          type: "approval",
          id,
          action: {
            kind: "write_file",
            path: script,
            new_file: true,
            content: 'DOSES = {"6%": 8, "8.25%": 6}\n\nfor gallons in range(1, 6):\n    print(gallons, {k: v * gallons for k, v in DOSES.items()})\n',
          },
        });
        const d = await decision;
        if (d === "deny") {
          on({ type: "tool_end", id: "w1", name: "write_file", ok: false, summary: "Declined", change: null });
          await stream(on, "All right, I won't write it. What would you like instead?");
        } else {
          on({ type: "tool_end", id: "w1", name: "write_file", ok: true, summary: windows ? "Created " + script + " (4 lines)" : "Created ~/projects/prep/doses.py (4 lines)", change: 7, file: script });
          on({ type: "tool_start", id: "r1", name: "run_command", summary: "Running: " + command });
          const id2 = nextApproval++;
          const d2 = new Promise<Decision>((r) => approvals.set(id2, r));
          on({
            type: "approval",
            id: id2,
            action: { kind: "run_command", command, cwd: project, sandboxed: !windows, network: false, destructive: false },
          });
          await d2;
          await sleep(400);
          on({ type: "tool_end", id: "r1", name: "run_command", ok: true, summary: "exit code 0", change: null });
          await stream(on, "Done. `doses.py` prints the dose for 1 to 5 gallons:\n\n```\n1 {'6%': 8, '8.25%': 6}\n2 {'6%': 16, '8.25%': 12}\n```");
        }
      } else {
        on({ type: "tool_start", id: "s1", name: "search_library", summary: `Searching for "${text.slice(0, 40)}"` });
        await sleep(500);
        on({ type: "tool_end", id: "s1", name: "search_library", ok: true, summary: "2 results: Making water safe to drink; family-plan", change: null });
        await stream(on, WATER_ANSWER);
      }
      on({
        type: "done",
        stats: { rounds: 2, prompt_tokens: 3000, completion_tokens: 240, tokens_per_second: 61.4, cancelled: false, cut_off: false, sources: [WATER_SOURCE], cited: [WATER_SOURCE], context_used: 3240 },
        title: "Sample chat",
      });
    },

    sourceDocument: async (id) => {
      await sleep(150);
      if (!WATER_DOCUMENT.passages.some((p) => p.id === id)) throw new Error("That source isn't in your libraries any more.");
      return { ...WATER_DOCUMENT, id };
    },
    sourceWindow: async ({ id, marks, matched }) => {
      const q = `source=${encodeURIComponent(id)}&marks=${encodeURIComponent(marks.join(","))}&matched=${matched ? 1 : ""}`;
      window.open(`${location.pathname}?${q}`, "_blank", "width=720,height=780");
    },
    sourceOpen: async () => {},
    onSource: async () => () => {},
    setWindowTitle: async (title) => {
      document.title = title;
    },

    reveal: async () => {},
    fileOpen: async () => {},
    notify: async (title, body) => console.log(`[notify] ${title}: ${body}`),
    setBadge: async (count) => console.log(`[badge] ${count}`),
    onOpenChat: async () => () => {},
    onFocus: async (cb) => {
      const on = () => cb(true);
      const off = () => cb(false);
      window.addEventListener("focus", on);
      window.addEventListener("blur", off);
      return () => {
        window.removeEventListener("focus", on);
        window.removeEventListener("blur", off);
      };
    },
    openUrl: async (url) => {
      window.open(url, "_blank");
    },
    pickFolder: async (title) => (title.includes("chats") ? (windows ? "C:\\Users\\you\\Documents" : "/Users/you/Documents") : project),
    pickSavePath: async (_title, name) => (windows ? `C:\\Users\\you\\Documents\\${name}` : `/Users/you/Documents/${name}`),
    pickFiles: async (title) =>
      title.startsWith("Attach")
        ? ["/Users/you/Pictures/IMG_2052.HEIC", "/Users/you/Documents/Prep/Well permit.pdf", "/Users/you/Downloads/maps.zip"]
        : ["/Users/you/Downloads/Gemma-5-4B-it-Q4_K_M.gguf"],
  };
}
