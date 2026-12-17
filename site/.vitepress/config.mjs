import { defineConfig } from 'vitepress'

export default defineConfig({
  base: '/rust-server/',
  title: 'rust-server',
  description:
    'One Genre-Agnostic Rust Substrate, Any MMO Genre — Server-authoritative distributed virtual world simulation engine.',
  cleanUrls: true,
  lastUpdated: true,
  ignoreDeadLinks: [/^\/api\//, /^\/rust-server\/api\//],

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
      { text: 'Benchmarks', link: '/benchmarks/' },
      { text: 'Developer Docs', link: '/docs/' },
      { text: 'API Reference', link: '/api/index.html', target: '_self' }
    ],
    sidebar: {
      '/docs/': [
        {
          text: 'Developer Portal',
          items: [
            { text: 'Overview', link: '/docs/' },
            { text: 'Cluster Architecture', link: '/docs/architecture' },
            { text: 'Wire Protocol & Client SDK', link: '/docs/wire-protocol' },
            { text: 'Gameplay Plugin Authoring', link: '/docs/gameplay-plugins' },
            { text: 'Kubernetes Cluster Ops', link: '/docs/kubernetes-ops' },
            { text: 'Cloud PoC Deployment', link: '/docs/cloud-deployment' },
            { text: 'Deterministic Incident Replay', link: '/docs/incident-replay' }
          ]
        },
        {
          text: 'Rustdoc API Reference',
          items: [
            { text: 'Workspace Crate Docs (/api/)', link: '/api/index.html', target: '_self' }
          ]
        }
      ]
    },
    socialLinks: [
      { icon: 'github', link: 'https://github.com/Jakousa/rust-server' }
    ],
    footer: {
      message: 'Open source under the MIT License. Built for studios, CTOs, and systems engineers.',
      copyright: 'Copyright © 2026 Jakousa / rust-server'
    }
  }
})
