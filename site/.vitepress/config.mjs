import { defineConfig } from 'vitepress'

export default defineConfig({
  base: '/rust-server/',
  title: 'rust-server',
  description:
    'One Genre-Agnostic Rust Substrate, Any MMO Genre — Server-authoritative distributed virtual world simulation engine.',
  cleanUrls: true,
  lastUpdated: true,

  head: [
    ['meta', { name: 'theme-color', content: '#e05d28' }],
    ['meta', { property: 'og:type', content: 'website' }],
    ['meta', { property: 'og:title', content: 'rust-server — Genre-Agnostic Rust MMO Engine' }],
    [
      'meta',
      {
        property: 'og:description',
        content:
          'One Genre-Agnostic Rust Substrate, Any MMO Genre. 88.05% delta-compression bandwidth reduction, 3.5s autonomous failover, 2PC live migration, HTTP/3 WebTransport + WSS.'
      }
    ]
  ],

  themeConfig: {
    siteTitle: 'rust-server',
    nav: [
      { text: 'Platform', link: '/#platform' },
      { text: 'Dual-Game Proof', link: '/#dual-game-proof' },
      { text: 'Benchmarks', link: '/#benchmarks' },
      { text: 'Quickstart', link: '/#quickstart' },
      { text: 'Developer Docs', link: '/docs/' }
    ],
    socialLinks: [
      { icon: 'github', link: 'https://github.com/Jakousa/rust-server' }
    ],
    footer: {
      message: 'Open source under the MIT License. Built for studios, CTOs, and systems engineers.',
      copyright: 'Copyright © 2026 Jakousa / rust-server'
    }
  }
})
