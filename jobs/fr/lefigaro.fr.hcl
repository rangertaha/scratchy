job "lefigaro.fr" {
  title    = "Le Figaro"
  lang     = "fr"
  enabled  = false
  schedule = "16 13 * * *"
  domains  = ["www.lefigaro.fr"]
  start_urls = [
    "https://www.lefigaro.fr/rss/figaro_actualites.xml",
    "https://www.lefigaro.fr/rss/figaro_politique.xml",
    "https://www.lefigaro.fr/rss/figaro_international.xml",
    "https://www.lefigaro.fr/politique",
    "https://www.lefigaro.fr/international",
  ]

  rule {
    id            = "feeds"
    allow         = ["^/rss/figaro_[a-z-]+\\.xml$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+(/[a-z0-9-]+)*/[a-z0-9-]+-\\d{8}$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    allow         = ["^/(politique|international|actualite-france|economie|sciences|culture|sports|societe)/?$"]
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

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "h1.fig-headline"
        priority = 10
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "css"
        value    = "p.fig-standfirst"
        priority = 10
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "p.fig-paragraph"
        priority = 10
      }
      selector {
        kind     = "css"
        value    = "article p"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".fig-content-metas__authors-container .fig-content-metas__author"
        priority = 10
      }
      selector {
        kind     = "jsonld"
        value    = "$..author..name"
        priority = 1
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 10
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..datePublished"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 10
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..dateModified"
        priority = 1
        transform "date" {
        }
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
