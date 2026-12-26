job "thechronicle.com.gh" {
  enabled  = false
  schedule = "20 16 * * *"
  topics   = ["economy, business and finance"]
  domains  = ["thechronicle.com.gh"]
  start_urls = [
    "https://thechronicle.com.gh/",
    "https://thechronicle.com.gh/feed/",
    "https://thechronicle.com.gh/comments/feed/",
    "https://thechronicle.com.gh/home-16/feed/",
    "https://thechronicle.com.gh/category/politics/feed/",
    "https://thechronicle.com.gh/category/nigeria/feed/",
    "https://thechronicle.com.gh/category/business/feed/",
    "https://thechronicle.com.gh/category/sports/feed/",
    "https://thechronicle.com.gh/category/opinion/feed/",
    "https://thechronicle.com.gh/category/health/feed/",
    "https://thechronicle.com.gh/category/entertainment/feed/",
    "https://thechronicle.com.gh/category/editorial/feed/",
    "https://thechronicle.com.gh/category/central/feed/",
    "https://thechronicle.com.gh/category/ashanti/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["thechronicle.com.gh"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/home\\-16/feed/$",
      "^/category/politics/feed/$",
      "^/category/nigeria/feed/$",
      "^/category/business/feed/$",
      "^/category/sports/feed/$",
      "^/category/opinion/feed/$",
      "^/category/health/feed/$",
      "^/category/entertainment/feed/$",
      "^/category/editorial/feed/$",
      "^/category/central/feed/$",
      "^/category/ashanti/feed/$",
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
    extractors    = ["article", "comment"]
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
    country  = "GH"
    city     = "Accra"
    wikidata = "Q3761"
  }
}
