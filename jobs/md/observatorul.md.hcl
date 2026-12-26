job "observatorul.md" {
  enabled  = false
  schedule = "5 3 * * *"
  domains  = ["observatorul.md"]
  start_urls = [
    "http://observatorul.md/",
    "https://observatorul.md/feed/",
    "https://observatorul.md/comments/feed/",
    "https://observatorul.md/tag/drochia/feed/",
    "https://observatorul.md/tag/floresti/feed/",
    "https://observatorul.md/tag/dezbateri/feed/",
    "https://observatorul.md/tag/vox/feed/",
    "https://observatorul.md/tag/sondaj/feed/",
    "https://observatorul.md/tag/diaspora/feed/",
    "https://observatorul.md/tag/advertoriale/feed/",
    "https://observatorul.md/tag/spot/feed/",
    "https://observatorul.md/category/anunturi/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["observatorul.md"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/tag/drochia/feed/$",
      "^/tag/floresti/feed/$",
      "^/tag/dezbateri/feed/$",
      "^/tag/vox/feed/$",
      "^/tag/sondaj/feed/$",
      "^/tag/diaspora/feed/$",
      "^/tag/advertoriale/feed/$",
      "^/tag/spot/feed/$",
      "^/category/anunturi/feed/$",
    ]
    content_types = ["xml"]
  }

  rule {
    id    = "articles"
    allow = ["^/"]
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country  = "MD"
    city     = "Soroca"
    wikidata = "Q853785"
  }
}
