// Colors are semantic tokens backed by CSS variables (src/theme/theme.css),
// so one class works in both the dark (default) and light themes. Never write
// raw hex in components; add a token instead.
const token = (name) => `rgb(var(--${name}) / <alpha-value>)`

/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    extend: {
      colors: {
        bg: token('bg'),
        surface: token('surface'),
        raised: token('raised'),
        line: token('line'),
        fg: token('fg'),
        muted: token('muted'),
        brand: token('brand'),
        ok: token('ok'),
        warn: token('warn'),
        crit: token('crit'),
        info: token('info'),
        unkn: token('unkn'),
        primary: token('primary'),
        'on-primary': token('on-primary'),
        'nav-active': token('nav-active'),
        paper: { DEFAULT: token('paper'), ...Object.fromEntries(['ink', 'quiet', 'hair', 'pale', 'accent', 'good', 'warn', 'bad', 'short'].map((n) => [n, token(`paper-${n}`)])) },
        ...Object.fromEntries([1, 2, 3, 4, 5, 6, 7, 8].map((n) => [`s${n}`, token(`s${n}`)])),
      },
      fontFamily: {
        sans: ['Geist Variable', 'system-ui', 'Segoe UI', 'Roboto', 'sans-serif'],
        mono: ['JetBrains Mono Variable', 'ui-monospace', 'Menlo', 'monospace'],
      },
    },
  },
  plugins: [],
}
