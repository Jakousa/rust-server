import { defineConfig } from 'vitepress'

export default defineConfig({
  base: '/',
  title: 'Shardspan',
  description:
    'One Genre-Agnostic Rust Substrate, Any MMO Genre — Server-authoritative distributed virtual world simulation engine.',
  cleanUrls: true,
  lastUpdated: true,
  ignoreDeadLinks: [/^\/api\//],
  markdown: {
    config(md) {
      const linkMap = {
        'docs/WIRE_PROTOCOL_AND_CLIENT_SDK.md': '/docs/wire-protocol',
        'docs/CLOUD_POC_DEPLOYMENT.md': '/docs/cloud-deployment',
        'Dockerfile': 'https://github.com/Jakousa/shardspan/blob/main/Dockerfile',
        'README.md': 'https://github.com/Jakousa/shardspan/blob/main/README.md',
        '../crates/schema/src/lib.rs': 'https://github.com/Jakousa/shardspan/blob/main/crates/schema/src/lib.rs',
        '../crates/gateway/src/lib.rs': 'https://github.com/Jakousa/shardspan/blob/main/crates/gateway/src/lib.rs',
        '../crates/client-wasm/src/lib.rs': 'https://github.com/Jakousa/shardspan/blob/main/crates/client-wasm/src/lib.rs'
      }
      const defaultLinkOpen = md.renderer.rules.link_open || ((tokens, idx, options, _env, self) => self.renderToken(tokens, idx, options))
      md.renderer.rules.link_open = (tokens, idx, options, env, self) => {
        const hrefIdx = tokens[idx].attrIndex('href')
        if (hrefIdx >= 0) {
          const href = tokens[idx].attrs[hrefIdx][1]
          const [base, hash] = href.split('#')
          if (linkMap[base]) {
            tokens[idx].attrs[hrefIdx][1] = hash ? `${linkMap[base]}#${hash}` : linkMap[base]
          }
        }
        return defaultLinkOpen(tokens, idx, options, env, self)
      }
    }
  },

  head: [
    ['meta', { name: 'theme-color', content: '#e05d28' }],
    ['meta', { property: 'og:type', content: 'website' }],
    ['meta', { property: 'og:title', content: 'Shardspan — Genre-Agnostic Distributed Rust MMO Engine' }],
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
    siteTitle: 'Shardspan',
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
      { icon: 'github', link: 'https://github.com/Jakousa/shardspan' }
    ],
    footer: {
      message: 'Open source under the MIT License. Built for studios, CTOs, and systems engineers.',
      copyright: 'Copyright © 2026 Jakousa / Shardspan'
    }
  }
})
