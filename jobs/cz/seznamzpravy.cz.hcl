job "seznamzpravy.cz" {
  title    = "Seznam Zprávy"
  lang     = "cs"
  enabled  = false
  schedule = "38 18 * * *"
  domains  = ["www.seznamzpravy.cz"]
  start_urls = [
    "https://www.seznamzpravy.cz/rss",
    "https://www.seznamzpravy.cz/",
    "https://www.seznamzpravy.cz/sekce/domaci-13",
  ]

  rule {
    id            = "1mlwa46u5s"
    allow         = ["^/rss$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/clanek/[a-z0-9-]+-\\d{6,}$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "7aahdcobcx"
    allow         = ["^/$", "^/sekce/(domaci|zahranicni|ekonomika|kultura|domaci-politika|domaci-kauzy)-\\d+$"]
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
        value    = "h1.speakable"
        priority = 3
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "css"
        value    = "p.speakable"
        priority = 4
        transform "trim" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 2
      }
      selector {
        kind     = "jsonld"
        value    = "$..description"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "div.speakable > p"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".mol-author_names a"
        priority = 6
        transform "trim" {
        }
      }
      selector {
        kind     = "css"
        value    = ".mol-author_names"
        priority = 5
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..author[*].name"
        priority = 4
      }
      selector {
        kind     = "jsonld"
        value    = "$..author.name"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 2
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
        priority = 2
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
