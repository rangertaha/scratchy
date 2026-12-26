job "nos.nl" {
  title       = "NOS"
  description = "NOS Nieuws, the Dutch public broadcaster's news"
  lang        = "nl"
  enabled     = false
  schedule    = "0 3 * * *"
  domains     = ["nos.nl"]
  start_urls  = ["https://nos.nl/nieuws/laatste"]

  rule {
    id            = "articles"
    hosts         = ["nos.nl"]
    allow         = ["^/artikel/\\d+-[a-z0-9-]+$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    hosts         = ["nos.nl"]
    allow         = ["^/nieuws/[a-z-]+$"]
    deny          = ["^/nieuws/laatste/videos$"]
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
        value    = "main h1"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].headline"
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
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "main p.text-styles-on-page"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = "main p"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].author..name"
        priority = 2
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
        value    = "meta[property='og:article:published_time']@content"
        priority = 3
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].datePublished"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "main time@datetime"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='og:article:modified_time']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..[?(@['@type']=='NewsArticle')].dateModified"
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
